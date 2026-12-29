//! Retain the last completed rigid scene in the renderer's existing HDR and
//! bloom attachments. A repeated simulation tick still executes the final
//! compositor and presents a fresh drawable. No GPU readbacks or hashes.
use super::{InstanceUploads, InstancedBatch, MaterialFrame, MaterialTextureKey, PbrRenderer};

#[derive(Default)]
pub(super) struct Retained {
    enabled: bool,
    pub valid: bool,
    pub reused: bool,
    batches: Vec<InstancedBatch>,
    instances: Vec<u8>,
    slots: Vec<usize>,
    textures: Vec<MaterialTextureKey>,
    opaque: Vec<usize>,
    double_sided: Vec<usize>,
    transparent: Vec<(usize, f32)>,
}

impl PbrRenderer {
    /// Opt in for rigid scenes updated at a lower rate than presentation.
    /// Animated, debug and oversized inputs always take the normal path.
    pub fn set_scene_reuse(&mut self, enabled: bool) {
        if enabled != self.retained.enabled {
            self.retained = Retained {
                enabled,
                ..Default::default()
            };
        }
    }

    /// True only after a successful submission that reused scene and bloom.
    pub fn last_scene_reused(&self) -> bool {
        self.retained.reused
    }
}

impl Retained {
    // Take the validity bit before acquiring the surface. A failed frame may
    // have already updated the renderer's uniform mirrors. It cannot be reused.
    pub fn begin(&mut self) -> bool {
        self.reused = false;
        std::mem::take(&mut self.valid)
    }

    pub fn eligible(&self, batches: &[InstancedBatch], byte_len: usize) -> bool {
        self.enabled
            && !batches.is_empty()
            && batches.len() <= 4096
            && byte_len <= 8 * 1024 * 1024
            && batches.iter().all(|b| b.skin_index == 0)
    }

    // Camera, lighting, cascades, compositor and material bytes are already
    // compared with the last upload by the renderer. Cover the remaining
    // visible inputs, including ordering and handles even if their bytes match.
    pub fn check(
        &mut self,
        clean: bool,
        batches: &[InstancedBatch],
        instances: &[u8],
        uploaded: Option<&[u8]>,
        frame: &MaterialFrame,
    ) -> bool {
        if clean
            && InstanceUploads::same_stream(uploaded.unwrap_or(&self.instances), instances)
            && self.batches == batches
            && self.slots == frame.batch_slot
            && self.textures == frame.keys
            && self.opaque == frame.opaque
            && self.double_sided == frame.double_sided
            && self.transparent == frame.transparent
        {
            return true;
        }
        self.batches.clear();
        self.batches.extend_from_slice(batches);
        if uploaded.is_none() {
            self.instances.clear();
            self.instances.extend_from_slice(instances);
        }
        self.slots.clone_from(&frame.batch_slot);
        self.textures.clone_from(&frame.keys);
        self.opaque.clone_from(&frame.opaque);
        self.double_sided.clone_from(&frame.double_sided);
        self.transparent.clone_from(&frame.transparent);
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ogre_core::{MaterialId, MeshId};

    #[test]
    fn web_reuses_uploaded_stream_only_while_matching() {
        let mut r = Retained::default();
        let frame = MaterialFrame::default();
        let live = [1; InstanceUploads::STRIDE];
        let mut prior = live;
        let mut batches = [InstancedBatch {
            mesh_id: MeshId(3),
            material_id: MaterialId(2),
            skin_index: 0,
            cast_shadows: true,
            first_instance: 0,
            instance_count: 1,
        }];
        assert!(!r.check(false, &batches, &live, Some(&prior), &frame));
        assert_eq!(r.instances.capacity(), 0);
        assert!(r.check(true, &batches, &live, Some(&prior), &frame));
        assert!(!r.check(true, &batches, &live, Some(&[]), &frame));
        prior[111] ^= 1;
        assert!(!r.check(true, &batches, &live, Some(&prior), &frame));
        batches[0].cast_shadows = false;
        assert!(!r.check(true, &batches, &live, Some(&live), &frame));
    }

    #[test]
    fn exact_inputs_and_successful_submission_required() {
        let mut r = Retained::default();
        let mut batches = [InstancedBatch {
            mesh_id: MeshId(1),
            material_id: MaterialId(2),
            skin_index: 0,
            cast_shadows: true,
            first_instance: 0,
            instance_count: 1,
        }];
        assert!(!r.eligible(&batches, 112));
        r.enabled = true;
        assert!(r.eligible(&batches, 112));
        assert!(!r.eligible(&batches, 8 * 1024 * 1024 + 1));
        assert!(!r.eligible(&[batches[0]; 4097], 112));
        let mut f = MaterialFrame::default();
        f.keys.push((None, None, None, None));
        f.batch_slot.push(0);
        f.opaque.push(0);
        assert!(!r.check(false, &batches, &[1, 2], None, &f));
        r.valid = true;
        assert!(r.begin());
        assert!(!r.begin()); // Simulate a failed acquisition.
        assert!(r.check(true, &batches, &[1, 2], None, &f));
        assert!(!r.check(false, &batches, &[1, 2], None, &f));
        assert!(!r.check(true, &batches, &[1, 3], None, &f));
        batches[0].cast_shadows = false;
        assert!(!r.check(true, &batches, &[1, 3], None, &f));
        f.keys.clear();
        assert!(!r.check(true, &batches, &[1, 3], None, &f));
        f.opaque.clear();
        f.transparent.push((0, 1.));
        assert!(!r.check(true, &batches, &[1, 3], None, &f));
        batches[0].skin_index = 1;
        assert!(!r.eligible(&batches, 112));
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod properties {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #![proptest_config(crate::properties::config())]

        #[test]
        fn uploaded_ranges_reconstruct_sparse_rows_across_shrink_and_regrowth(
            sizes in prop::collection::vec(0usize..160, 4..20),
            edit in 0usize..InstanceUploads::STRIDE, step in 2usize..6,
        ) {
            const ROW: usize = InstanceUploads::STRIDE;
            let mut uploader = InstanceUploads::default();
            let mut device = vec![0xa5; 160 * ROW];
            let mut rows = Vec::new();
            for (frame, count) in sizes.into_iter().enumerate() {
                rows.resize(count * ROW, 0);
                for i in (frame % step..count).step_by(step) {
                    rows[i * ROW + edit] ^= 0x80;
                }
                let dirty = rows.chunks_exact(ROW).enumerate().filter(|(i, data)| {
                    uploader.previous.get(i * ROW..(i + 1) * ROW) != Some(*data)
                }).count();
                let mut writes = 0;
                uploader.write(&rows, |offset, bytes, _| {
                    device[offset..offset + bytes.len()].copy_from_slice(bytes);
                    writes += 1;
                    (bytes.len() as u32, 1)
                });
                prop_assert_eq!(uploader.stats[0] as usize, dirty);
                prop_assert!(writes <= InstanceUploads::MAX_WRITES);
                prop_assert_eq!(&device[..rows.len()], &rows);
            }
        }

        #[test]
        fn only_identical_presented_inputs_can_reuse_the_previous_image(
            offset in 0usize..InstanceUploads::STRIDE, bit in 0u8..8,
            count in 1u32..64, mesh in any::<u32>()
        ) {
            use ogre_core::{MaterialId, MeshId};
            let mut state = Retained::default();
            let mut frame = MaterialFrame::default();
            frame.keys.push((None, None, None, None));
            let batches = [InstancedBatch {
                mesh_id: MeshId(mesh), material_id: MaterialId(0), skin_index: 0,
                first_instance: 0, instance_count: count, cast_shadows: true,
            }];
            let mut data = vec![0; count as usize * InstanceUploads::STRIDE];
            let previous = data.clone();
            prop_assert!(!state.check(false, &batches, &data, Some(&previous), &frame));
            state.valid = true;
            let presented = state.begin();
            prop_assert!(state.check(presented, &batches, &data, Some(&previous), &frame));
            let missing = state.begin();
            prop_assert!(!state.check(missing, &batches, &data, Some(&previous), &frame));
            let tail = data.len() - InstanceUploads::STRIDE;
            data[tail + offset] ^= 1 << bit;
            prop_assert!(!InstanceUploads::words_match(&data[tail..], &previous[tail..]));
            prop_assert!(!state.check(true, &batches, &data, Some(&previous), &frame));
            frame.keys[0].0 = Some(mesh);
            prop_assert!(!state.check(true, &batches, &data, Some(&data), &frame));
        }
    }
}
