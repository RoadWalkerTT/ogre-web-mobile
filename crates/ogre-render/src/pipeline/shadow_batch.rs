//! Native-only load-time stream sharing and depth-only instancing.
use super::{shadow_overlaps, InstancedBatch, StreamInstance, StreamVertex, SHADOW_CASCADE_COUNT};
use ogre_core::Vec3;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::mem::size_of_val;

const MAX_COMPARE_BYTES: usize = 8 << 20;
const MAX_SOURCES: usize = 2048;
const MAX_BATCHES: usize = 4096;
const MAX_EXTRA_ROWS: usize = 4096;

struct Source {
    id: u32,
    vertices: Box<[StreamVertex]>,
    indices: Box<[u32]>,
}

/// Bounded staging for immutable, unskinned mesh streams in a single load.
/// Only use IDs whose buffers remain unchanged while the table is live.
/// Drop before the first frame, resource reset or any buffer replacement.
#[derive(Default)]
pub struct ImmutableUploads {
    sources: HashMap<u64, Source>,
    bytes: usize,
}

fn fingerprint(vertices: &[StreamVertex], indices: &[u32]) -> u64 {
    let mut hash = DefaultHasher::new();
    bytemuck::cast_slice::<_, u8>(vertices).hash(&mut hash);
    indices.hash(&mut hash);
    hash.finish()
}

impl ImmutableUploads {
    /// A hash hit is only a candidate. Verify both byte streams exactly,
    /// including tint, packed tangents, signed zero and topology.
    pub fn find(&self, vertices: &[StreamVertex], indices: &[u32]) -> Option<u32> {
        if self.bytes < size_of_val(vertices) + size_of_val(indices) {
            return None;
        }
        let source = self.sources.get(&fingerprint(vertices, indices))?;
        (source.indices.as_ref() == indices
            && bytemuck::cast_slice::<_, u8>(&source.vertices)
                == bytemuck::cast_slice::<_, u8>(vertices))
        .then_some(source.id)
    }

    /// Move the decoded vertex storage into staging. When the staging
    /// budget is full, subsequent unique meshes follow the normal path.
    pub fn remember(&mut self, id: u32, vertices: Vec<StreamVertex>, indices: &[u32]) {
        let size = size_of_val(vertices.as_slice()) + size_of_val(indices);
        if self.sources.len() >= MAX_SOURCES || size > MAX_COMPARE_BYTES - self.bytes {
            return;
        }
        if let std::collections::hash_map::Entry::Vacant(slot) =
            self.sources.entry(fingerprint(&vertices, indices))
        {
            slot.insert(Source {
                id,
                vertices: vertices.into_boxed_slice(),
                indices: indices.into(),
            });
            self.bytes += size;
        }
    }
}

pub(super) struct Tiles {
    pub count: usize,
    pub extent: Option<[f32; 2]>,
    pub eye: Vec3,
    pub forward: Vec3,
    pub splits: [f32; SHADOW_CASCADE_COUNT],
}

impl Tiles {
    fn mask(&self, batch: &InstancedBatch, rows: &[StreamInstance]) -> u8 {
        let mut mask = (1u8 << self.count) - 1;
        // Already grouped ranges retain all tiles, matching the original pass.
        if let Some(extent) = self.extent.filter(|_| batch.instance_count == 1) {
            let model = &rows[batch.first_instance as usize].transform.model_col3;
            let depth = (Vec3::from_slice(model) - self.eye).dot(self.forward);
            for tile in 0..SHADOW_CASCADE_COUNT {
                if !shadow_overlaps(depth, extent, tile, &self.splits) {
                    mask &= !(1 << tile);
                }
            }
        }
        mask
    }
}

// The originals stay in the colour pass and in the pose cache at their
// exact original indices. A zero mask suppresses only a merged follower.
#[derive(Default)]
pub(super) struct Groups {
    visible: Vec<(usize, u8)>,
    changes: Vec<Option<(InstancedBatch, u8)>>,
}

impl Groups {
    pub fn clear(&mut self) {
        self.visible.clear();
        self.changes.clear();
    }

    pub fn prepare<Key: Ord>(
        &mut self,
        batches: &[InstancedBatch],
        rows: &mut Vec<StreamInstance>,
        tiles: Tiles,
        geometry: impl Fn(u32) -> Option<Key>,
    ) {
        self.clear();
        if batches.len() > MAX_BATCHES || rows.len() > MAX_EXTRA_ROWS {
            return;
        }
        let original = rows.len();
        for (index, b) in batches.iter().enumerate() {
            if !b.cast_shadows
                || b.skin_index != 0
                || b.instance_count == 0
                || geometry(b.mesh_id.0).is_none()
            {
                continue;
            }
            if b.first_instance.saturating_add(b.instance_count) as usize > original {
                continue;
            }
            let mask = tiles.mask(b, rows);
            if mask != 0 {
                self.visible.push((index, mask));
            }
        }
        let key = |&(index, mask): &(usize, u8)| (geometry(batches[index].mesh_id.0), mask);
        self.visible.sort_unstable_by_key(key);
        for group in self.visible.chunk_by(|a, b| key(a) == key(b)) {
            if group.len() < 2 {
                continue;
            }
            // Overlapping input ranges are legal. Cap the number of appended
            // rows independently of the number of inputs, even with aliases.
            let extra: usize = group
                .iter()
                .map(|&(i, _)| batches[i].instance_count as usize)
                .sum();
            if rows.len() - original + extra > MAX_EXTRA_ROWS {
                continue;
            }
            let start = rows.len() as u32;
            if self.changes.is_empty() {
                self.changes.resize(batches.len(), None);
            }
            for &(i, _) in group {
                let b = batches[i];
                let first = b.first_instance as usize;
                rows.extend_from_within(first..first + b.instance_count as usize);
                self.changes[i] = Some((b, 0));
            }
            let (lead, mask) = group[0];
            self.changes[lead] = Some((
                InstancedBatch {
                    first_instance: start,
                    instance_count: extra as u32,
                    ..batches[lead]
                },
                mask,
            ));
        }
    }

    pub fn replacement<'a>(
        &'a self,
        index: usize,
        tile: usize,
        original: &'a InstancedBatch,
    ) -> Option<&'a InstancedBatch> {
        match self.changes.get(index).and_then(Option::as_ref) {
            Some((batch, mask)) => (mask & (1 << tile) != 0).then_some(batch),
            None => Some(original),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytemuck::Zeroable;
    use ogre_core::{MaterialId, MeshId};

    fn row(depth: f32) -> StreamInstance {
        let mut row = StreamInstance::zeroed();
        row.transform.model_col3 = [0., 0., depth, 1.];
        row
    }

    fn caster(id: u32) -> InstancedBatch {
        InstancedBatch {
            first_instance: id,
            instance_count: 1,
            cast_shadows: true,
            skin_index: 0,
            mesh_id: MeshId(id),
            material_id: MaterialId(id),
        }
    }

    fn tiles() -> Tiles {
        Tiles {
            count: 4,
            extent: Some([1., 1.]),
            eye: Vec3::ZERO,
            forward: Vec3::Z,
            splits: [10., 20., 40.],
        }
    }

    #[test]
    fn upload_sharing_requires_an_exact_match_even_on_a_hash_collision() {
        let mut table = ImmutableUploads::default();
        let data = vec![StreamVertex::zeroed(); 3];
        let indices = [0, 1, 2];
        table.remember(7, data.clone(), &indices);
        assert_eq!(table.find(&data, &indices), Some(7));
        assert_eq!(table.find(&data, &[2, 1, 0]), None);
        let mut alias = data.clone();
        alias[1].color[1] = -0.0;
        let key = fingerprint(&data, &indices);
        let candidate = table.sources.remove(&key).unwrap();
        table
            .sources
            .insert(fingerprint(&alias, &indices), candidate);
        assert_eq!(table.find(&alias, &indices), None);
    }

    #[test]
    fn immutable_stream_budget_falls_back_without_evicting_previous_matches() {
        let mut table = ImmutableUploads::default();
        let vertices = vec![StreamVertex::zeroed()];
        for id in 0..=MAX_SOURCES as u32 {
            let mut v = vertices.clone();
            v[0].color[0] = id as f32;
            table.remember(id, v, &[0]);
        }
        assert_eq!(table.sources.len(), MAX_SOURCES);
        assert_eq!(table.find(&vertices, &[0]), Some(0));
        let mut full = ImmutableUploads {
            bytes: MAX_COMPARE_BYTES - 1,
            ..Default::default()
        };
        full.remember(2, vertices, &[0]);
        assert!(full.sources.is_empty());
    }

    #[test]
    fn preserves_main_rows_and_pose_slots_and_matches_original_cascade_membership() {
        let mut groups = Groups::default();
        let mut rows = vec![
            row(3.),
            row(6.),
            row(4.),
            row(18.),
            row(3.),
            row(3.),
            row(3.),
        ];
        rows[0].blend[0] = 0.25;
        rows[2].blend[0] = 0.5;
        let original = rows.clone();
        let mut batches: Vec<_> = (0..rows.len() as u32).map(caster).collect();
        batches[1].skin_index = 1;
        batches[4].cast_shadows = false;
        // Batch 5 has a distinct index buffer, batch 6 a distinct vertex buffer.
        groups.prepare(&batches, &mut rows, tiles(), |id| {
            Some((id == 5, id == 6, 3))
        });
        assert_eq!(rows.len(), original.len() + 2);
        assert_eq!(
            bytemuck::cast_slice::<_, u8>(&rows[..original.len()]),
            bytemuck::cast_slice::<_, u8>(&original)
        );
        for i in [1, 3, 4, 5, 6] {
            assert_eq!(groups.replacement(i, 0, &batches[i]), Some(&batches[i]));
        }
        for tile in 0..4 {
            let mut blends = vec![];
            for i in [0, 2] {
                if let Some(batch) = groups.replacement(i, tile, &batches[i]) {
                    assert_eq!(batch.first_instance as usize, original.len());
                    assert_eq!(batch.instance_count, 2);
                    blends.extend(
                        rows[batch.first_instance as usize..]
                            .iter()
                            .map(|r| r.blend[0]),
                    );
                }
            }
            blends.sort_by(f32::total_cmp);
            if tile == 0 || tile == 3 {
                assert_eq!(blends, [0.25, 0.5]);
            } else {
                assert!(blends.is_empty());
            }
        }
        groups.clear();
        assert_eq!(groups.replacement(2, 1, &batches[2]), Some(&batches[2]));
    }

    #[test]
    fn excessive_batches_and_overlapping_ranges_retain_original_draws() {
        let mut groups = Groups::default();
        let batch = InstancedBatch {
            instance_count: MAX_EXTRA_ROWS as u32,
            ..caster(0)
        };
        let mut rows = vec![row(3.); MAX_EXTRA_ROWS];
        for count in [2, MAX_BATCHES + 1] {
            groups.prepare(&vec![batch; count], &mut rows, tiles(), Some);
            assert_eq!(rows.len(), MAX_EXTRA_ROWS);
            assert_eq!(groups.replacement(0, 0, &batch), Some(&batch));
        }
    }
}
