//! Index locality for the depth-only pass. Never change the colour draw order.
//! The depth shader writes only depth, with no cutouts or primitive IDs.
//! Immutable streams may share positions across UV and normal seams. Match
//! every input of the position calculation, including inactive shape slots.
use super::StreamVertex;

const WINDOW: u32 = 48;
const MAX_INDICES: usize = 3 * 1024 * 1024;

// Approximate vertex invocations in independent batches of 64 triangles.
fn fetches(indices: &[u32], seen: &mut [u32]) -> usize {
    seen.fill(0);
    let mut n = 0;
    for (i, chunk) in indices.chunks(192).enumerate() {
        let stamp = i as u32 + 1;
        for &v in chunk {
            let last = &mut seen[v as usize];
            if *last != stamp {
                *last = stamp;
                n += 1;
            }
        }
    }
    n
}

// A missed match costs one vertex. A false match could deform a shadow.
// Hash only XYZ, verify the entire depth key bitwise, and bound probe work
// even when many different joints share a position.
fn representatives(vertices: &[StreamVertex]) -> Option<Vec<u32>> {
    let mut slots = vec![u32::MAX; (vertices.len() * 2).next_power_of_two()];
    let mask = slots.len() - 1;
    let mut unique = 0;
    let map = vertices
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let xyz = v.vertex.position.map(f32::to_bits);
            let hash = xyz.into_iter().fold(0u32, |h, x| {
                (h ^ x).wrapping_mul(0x9e3779b1).rotate_left(15)
            });
            for step in 0..16 {
                let entry = &mut slots[(hash as usize).wrapping_add(step) & mask];
                if *entry == u32::MAX {
                    *entry = i as u32;
                    break;
                }
                let other = &vertices[*entry as usize];
                if xyz == other.vertex.position.map(f32::to_bits)
                    && v.vertex.joints == other.vertex.joints
                    && v.vertex.weights.map(f32::to_bits) == other.vertex.weights.map(f32::to_bits)
                    && v.displacements == other.displacements
                {
                    return *entry;
                }
            }
            unique += 1;
            i as u32
        })
        .collect();
    (unique * 100 <= vertices.len() * 95).then_some(map)
}

// A small primitive can be repeated thousands of times per cascade.
// Keep the triangle list in its original order and require a substantial
// reduction in the number of *referenced* vertices before duplicating it.
pub(super) fn small_caster(vertices: &[StreamVertex], indices: &[u32]) -> Option<Vec<u32>> {
    if !(1..=192).contains(&vertices.len())
        || !(3..=192).contains(&indices.len())
        || !indices.len().is_multiple_of(3)
        || indices.iter().any(|&i| i as usize >= vertices.len())
    {
        return None;
    }
    let map = representatives(vertices)?;
    let welded: Vec<_> = indices.iter().map(|&i| map[i as usize]).collect();
    let mut seen = [0; 192];
    (4 * fetches(&welded, &mut seen) <= 3 * fetches(indices, &mut seen)).then_some(welded)
}

pub(super) fn prepare(
    count: usize,
    indices: &[u32],
    immutable: Option<&[StreamVertex]>,
) -> Option<(Vec<u32>, bool)> {
    if !(32768..=MAX_INDICES).contains(&indices.len())
        || !indices.len().is_multiple_of(3)
        || !(1..=1 << 20).contains(&count)
        || indices.iter().any(|&v| v as usize >= count)
    {
        return None;
    }
    let mut stamps = vec![0; count];
    let before = fetches(indices, &mut stamps);
    stamps.fill(0);
    let ordered = traverse(indices, &mut stamps);
    let best = fetches(&ordered, &mut stamps);
    if let Some(map) = immutable
        .filter(|v| v.len() == count)
        .and_then(representatives)
    {
        let welded: Vec<_> = indices.iter().map(|&i| map[i as usize]).collect();
        stamps.fill(0);
        let candidate = traverse(&welded, &mut stamps);
        if fetches(&candidate, &mut stamps) * 100 <= best.min(before) * 95 {
            return Some((candidate, true));
        }
    }
    (best * 100 <= before * 95).then_some((ordered, false))
}

fn traverse(indices: &[u32], stamps: &mut [u32]) -> Vec<u32> {
    // Each triangle appears in three contiguous incident-face lists. Recording
    // repeated vertices separately also handles degenerate triangles exactly.
    let mut live = vec![0u32; stamps.len()];
    for &v in indices {
        live[v as usize] += 1;
    }
    let mut ends = Vec::with_capacity(live.len() + 1);
    ends.push(0);
    for &n in &live {
        ends.push(ends.last().unwrap() + n);
    }
    let mut faces = vec![0u32; indices.len()];
    for (i, &v) in indices.iter().enumerate().rev() {
        let end = &mut ends[v as usize + 1];
        *end -= 1;
        faces[*end as usize] = (i / 3) as u32;
    }
    let mut emitted = vec![false; indices.len() / 3];
    let mut result = Vec::with_capacity(indices.len());
    let mut tick = WINDOW + 1;
    let mut stack = Vec::with_capacity(indices.len());
    for &seed in indices {
        let mut v = seed as usize;
        while live[v] != 0 {
            let start = result.len();
            let begin = ends[v + 1] as usize;
            // The end markers now hold the starts of the incidence lists.
            let end = ends.get(v + 2).map_or(indices.len(), |&x| x as usize);
            for &face in &faces[begin..end] {
                if std::mem::replace(&mut emitted[face as usize], true) {
                    continue;
                }
                let offset = face as usize * 3;
                for &x in &indices[offset..offset + 3] {
                    result.push(x);
                    live[x as usize] -= 1;
                    let stamp = &mut stamps[x as usize];
                    if tick - *stamp > WINDOW {
                        *stamp = tick;
                        tick += 1;
                    }
                }
            }
            // Prefer the oldest vertex whose remaining fan fits in the FIFO.
            let mut next = None;
            for &x in &result[start..] {
                let x = x as usize;
                if live[x] != 0 {
                    let age = tick - stamps[x];
                    let score = if 2 * live[x] + age <= WINDOW { age } else { 0 };
                    if next.is_none_or(|(_, best)| score > best) {
                        next = Some((x, score));
                    }
                }
            }
            stack.extend_from_slice(&result[start..]);
            if let Some((x, _)) = next {
                v = x;
            } else {
                let Some(x) = std::iter::from_fn(|| stack.pop()).find(|&x| live[x as usize] != 0)
                else {
                    break;
                };
                v = x as usize;
            }
        }
    }
    debug_assert_eq!(result.len(), indices.len());
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn small_casters_keep_bit_exact_positions_in_order() {
        use super::super::{GpuMesh, MeshData};
        let cube = MeshData::unit_cube("seams");
        let vertices = GpuMesh::vertices(&cube);
        let depth = small_caster(&vertices, &cube.indices).unwrap();
        assert_eq!(fetches(&cube.indices, &mut [0; 24]), 24);
        assert_eq!(fetches(&depth, &mut [0; 24]), 8);
        assert_eq!(depth.len(), cube.indices.len());
        for (&a, &b) in cube.indices.iter().zip(&depth) {
            assert_eq!(
                cube.vertices[a as usize].position.map(f32::to_bits),
                cube.vertices[b as usize].position.map(f32::to_bits)
            );
        }
        assert!(small_caster(&vertices, &depth).is_none());
        for invalid in [&[][..], &[0, 2], &[0, 1, 24], &[0; 195]] {
            assert!(small_caster(&vertices, invalid).is_none());
        }
        let mut v = vec![vertices[0]; 4];
        let indices = [0, 1, 2, 0, 1, 3];
        v[0].vertex.position[0] = 0.0;
        v[1].vertex.position[0] = -0.0;
        v[2].vertex.weights[0] = 1.;
        v[3].displacements[0][3] = 1;
        assert!(small_caster(&v, &indices).is_none());
        v[1] = v[0];
        assert_eq!(small_caster(&v, &indices).unwrap(), [0, 0, 2, 0, 0, 3]);
    }

    fn triangles(stream: &[u32]) -> Vec<[u32; 3]> {
        let mut list: Vec<_> = stream.chunks_exact(3).map(|t| [t[0], t[1], t[2]]).collect();
        list.sort_unstable();
        list
    }
    #[test]
    fn preserves_faces_winding_and_multiplicity() {
        let input = [
            0, 1, 1, 5, 4, 3, 8, 8, 8, 1, 2, 3, 5, 4, 3, 0, 0, 2, 9, 7, 9,
        ];
        let reordered = traverse(&input, &mut [0; 10]);
        assert_eq!(triangles(&input), triangles(&reordered));
        assert_eq!(reordered, traverse(&input, &mut [0; 10]));
    }
    #[test]
    fn guards_memory_and_skips_poor_candidates() {
        assert!(prepare(1, &[0; 3], None).is_none());
        assert!(prepare(1, &vec![0; 33001], None).is_none());
        assert!(prepare(1, &vec![1; 33000], None).is_none());
        assert!(prepare(1, &vec![0; 33000], None).is_none());
        assert!(prepare(usize::MAX, &vec![0; 33000], None).is_none());
        let repeated: Vec<_> = (0..1200).cycle().take(36000).collect();
        let ordered = prepare(1200, &repeated, None).unwrap().0;
        assert_eq!(triangles(&ordered), triangles(&repeated));
    }

    #[test]
    fn seams_require_identical_skin_and_all_shape_slots() {
        use bytemuck::Zeroable;
        let mut vertices = [StreamVertex::zeroed(); 8];
        vertices[1].vertex.normal[0] = 1.;
        vertices[1].vertex.uv[1] = 1.;
        vertices[2].vertex.position[0] = -0.;
        vertices[3].vertex.joints[3] = 1;
        vertices[4].vertex.weights[0] = -0.;
        vertices[5].displacements[2][0] = 1;
        vertices[6].displacements[2][3] = 1;
        vertices[7].displacements[0][3] = 2;
        assert_eq!(
            representatives(&vertices).unwrap(),
            [0, 0, 2, 3, 4, 5, 6, 7]
        );
    }

    #[test]
    fn depth_welding_is_immutable_only_and_preserves_all_projected_faces() {
        use bytemuck::Zeroable;
        let mut vertices = vec![StreamVertex::zeroed(); 36000];
        for (i, v) in vertices.iter_mut().enumerate() {
            v.vertex.position[0] = (i % 1200) as f32;
            v.vertex.uv[0] = i as f32;
        }
        let indices: Vec<_> = (0..36000).collect();
        assert!(prepare(vertices.len(), &indices, None).is_none());
        let (result, welded) = prepare(vertices.len(), &indices, Some(&vertices)).unwrap();
        assert!(welded);
        let projected: Vec<_> = indices.iter().map(|i| i % 1200).collect();
        assert_eq!(triangles(&projected), triangles(&result));
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod properties {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #![proptest_config(crate::properties::config())]

        #[test]
        fn reordering_keeps_oriented_faces_including_degenerates(
            faces in prop::collection::vec(prop::array::uniform3(0u32..64), 1..300)
        ) {
            let ordered = traverse(faces.as_flattened(), &mut [0; 64]);
            let mut actual: Vec<_> = ordered.chunks_exact(3).map(|f| [f[0], f[1], f[2]]).collect();
            let mut expected = faces;
            actual.sort_unstable();
            expected.sort_unstable();
            prop_assert_eq!(actual, expected);
        }

        #[test]
        fn seam_welding_compares_every_joint_weight_and_morph_component(
            slot in 0usize..4, morph in 0usize..3, value in 1u16..64,
            mismatch in 0u8..4, invalid in 6u32..=u32::MAX
        ) {
            use bytemuck::Zeroable;
            let mut vertices = [StreamVertex::zeroed(); 6];
            vertices[1].vertex.uv[0] = 1.;
            match mismatch {
                0 => vertices[2].vertex.joints[slot] = value,
                1 => vertices[2].vertex.weights[slot] = f32::from(value) / 64.,
                2 => vertices[2].displacements[morph][slot] = u32::from(value),
                _ => vertices[2].vertex.position[morph] = -0.,
            }
            let indices = [0, 1, 2, 3, 4, 5];
            let depth = small_caster(&vertices, &indices).unwrap();
            prop_assert_eq!(depth, [0, 0, 2, 0, 0, 0]);
            prop_assert!(small_caster(&vertices, &[0, 1, invalid]).is_none());
        }
    }
}
