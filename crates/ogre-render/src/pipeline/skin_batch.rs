//! Dense palette upload for a visible group of independently posed characters.
//! Slot zero stays reserved for identity. Unused joints must also be identity,
//! including when a smaller skeleton takes a slot used by a larger one.
use super::{Mat4, PbrRenderer, SkinUniform};
use crate::uniforms::MAX_SKIN_JOINTS;
use std::mem::size_of;

fn valid(counts: &[u8], matrices: &[f32]) -> bool {
    !counts.is_empty()
        && counts.len() <= 256
        && counts
            .iter()
            .all(|&n| (1..=MAX_SKIN_JOINTS).contains(&(n as usize)))
        && counts.iter().map(|&n| n as usize * 16).sum::<usize>() == matrices.len()
        && matrices.iter().all(|v| v.is_finite())
}

fn stage(
    staging: &mut [u8],
    stride: usize,
    counts: &[u8],
    matrices: &[f32],
) -> std::ops::Range<usize> {
    let identity = SkinUniform::identity();
    let pad = bytemuck::bytes_of(&identity);
    let mut span = 0..0;
    let mut offset = 0;
    for (i, &n) in counts.iter().enumerate() {
        let start = (i + 1) * stride;
        let end = start + pad.len();
        let next = offset + n as usize * 16;
        let bytes = bytemuck::cast_slice(&matrices[offset..next]);
        offset = next;
        let (active, unused) = staging[start..end].split_at_mut(bytes.len());
        // A palette uses a fixed dynamic stride, but the upload need only
        // extend through the last changed data. A shorter replacement must
        // still clear any old joints, including those from single-slot writes.
        let split = start + bytes.len();
        if active != bytes {
            active.copy_from_slice(bytes);
            if span.end == 0 {
                span.start = start;
            }
            span.end = split;
        }
        let tail = &pad[bytes.len()..];
        if unused != tail {
            unused.copy_from_slice(tail);
            if span.end == 0 {
                span.start = split;
            }
            span.end = end;
        }
    }
    span
}

impl PbrRenderer {
    /// Palettes for slots 1..=counts.len(), column-major joint matrices without
    /// uniform padding. Invalid input never changes the staging buffer.
    /// Returns the number of staged bytes, or None when validation fails.
    pub fn update_skin_batch(&mut self, counts: &[u8], matrices: &[f32]) -> Option<usize> {
        if !valid(counts, matrices) {
            return None;
        }
        self.ensure_skin_capacity(counts.len() + 1);
        if self.vulkan.is_some() {
            // Preserve the Vulkan frame scheduler's per-frame dirty tracking.
            let mut block = [Mat4::IDENTITY; MAX_SKIN_JOINTS];
            let mut data = matrices.chunks_exact(16);
            for (i, &n) in counts.iter().enumerate() {
                let joints = &mut block[..n as usize];
                for m in joints.iter_mut() {
                    *m = Mat4::from_cols_slice(data.next().unwrap());
                }
                self.update_skin_palette((i + 1) as u32, joints);
            }
            return Some(counts.len() * size_of::<SkinUniform>());
        }
        let span = stage(
            &mut self.skin_staging,
            self.skin_stride as usize,
            counts,
            matrices,
        );
        let uploaded = span.len();
        if uploaded != 0 {
            self.queue.write_buffer(
                &self.skin_buffer,
                span.start as u64,
                &self.skin_staging[span],
            );
        }
        Some(uploaded)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validate_before_staging() {
        assert!(valid(&[1, 64], &[0.; 65 * 16]));
        for counts in [&[][..], &[0], &[65], &[1; 257], &[1, 0]] {
            assert!(!valid(
                counts,
                &vec![0.; counts.iter().map(|&v| v as usize * 16).sum()]
            ));
        }
        assert!(!valid(&[1], &[0.; 17]));
        assert!(!valid(&[1], &[f32::NAN; 16]));
    }
    #[test]
    fn tiny_palettes_keep_dynamic_offsets_but_skip_trailing_identity() {
        let stride = size_of::<SkinUniform>();
        let mut staging = bytemuck::cast_slice::<_, u8>(&[SkinUniform::identity(); 4]).to_vec();
        let mut joint = Mat4::IDENTITY;
        joint.w_axis.z = 4.;
        let data = joint.to_cols_array().repeat(3);
        let joint_bytes = size_of::<Mat4>();
        assert_eq!(
            stage(&mut staging, stride, &[2, 1], &data),
            stride..2 * stride + joint_bytes
        );
        assert!(stage(&mut staging, stride, &[2, 1], &data).is_empty());
        assert_eq!(
            stage(&mut staging, stride, &[2, 1], &[0.; 48]),
            stride..2 * stride + joint_bytes
        );
        assert_eq!(
            &staging[2 * stride + joint_bytes..3 * stride],
            &bytemuck::bytes_of(&SkinUniform::identity())[joint_bytes..]
        );
    }

    #[test]
    fn independent_palettes_match_legacy_and_clean_unused_joints() {
        let size = size_of::<SkinUniform>();
        let stride = size + 256;
        let mut staging = vec![19; stride * 4];
        let mut rows = [Mat4::IDENTITY; 4];
        for (i, m) in rows.iter_mut().enumerate() {
            m.w_axis.x = i as f32 + 1.;
        }
        let data: Vec<f32> = rows.iter().flat_map(|m| m.to_cols_array()).collect();
        assert_eq!(
            stage(&mut staging, stride, &[1, 2, 1], &data),
            stride..stride * 3 + size
        );
        for (i, ms) in [&rows[0..1], &rows[1..3], &rows[3..4]].iter().enumerate() {
            let start = (i + 1) * stride;
            assert_eq!(
                &staging[start..start + size],
                bytemuck::bytes_of(&SkinUniform::from_matrices(ms))
            );
            assert!(staging[start + size..start + stride]
                .iter()
                .all(|&b| b == 19));
        }
        assert!(stage(&mut staging, stride, &[1, 2, 1], &data).is_empty());
        assert_eq!(
            stage(&mut staging, stride, &[1, 1], &data[..32]),
            stride * 2 + size_of::<Mat4>()..stride * 2 + size
        );
        assert_eq!(
            &staging[2 * stride..2 * stride + size],
            bytemuck::bytes_of(&SkinUniform::from_matrices(&rows[1..2]))
        );
        assert!(staging[..stride].iter().all(|&b| b == 19));
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod properties {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #![proptest_config(crate::properties::config())]

        #[test]
        fn dense_uploads_clear_unused_joints_without_crossing_palette_boundaries(
            counts in prop::collection::vec(1u8..=64, 1..10), padding in 0usize..5
        ) {
            let stride = size_of::<SkinUniform>() + 256 * padding;
            let mut staging = vec![0x5a; stride * (counts.len() + 2)];
            let mut device = staging.clone();
            let mut expected = staging.clone();
            for widths in [counts.clone(), counts.iter().map(|&n| 65 - n).collect()] {
                let mut packed = Vec::new();
                for (index, &width) in widths.iter().enumerate() {
                    let mut joints = Vec::new();
                    for joint in 0..width {
                        let m = Mat4::from_translation(ogre_core::Vec3::new(index as f32, joint as f32, 1.));
                        packed.extend(m.to_cols_array());
                        joints.push(m);
                    }
                    let start = (index + 1) * stride;
                    expected[start..start + size_of::<SkinUniform>()]
                        .copy_from_slice(bytemuck::bytes_of(&SkinUniform::from_matrices(&joints)));
                }
                prop_assert!(valid(&widths, &packed));
                let range = stage(&mut staging, stride, &widths, &packed);
                device[range.clone()].copy_from_slice(&staging[range]);
                prop_assert_eq!(&device, &expected);
                prop_assert!(stage(&mut staging, stride, &widths, &packed).is_empty());
                prop_assert!(!valid(&widths, &packed[1..]));
                packed[0] = f32::NAN;
                prop_assert!(!valid(&widths, &packed));
            }
        }

        #[test]
        fn reject_oversized_joint_or_palette_counts_even_with_matching_payloads(
            joints in 65u8..=255, count in 257usize..500
        ) {
            prop_assert!(!valid(&[joints], &vec![1.; usize::from(joints) * 16]));
            prop_assert!(!valid(&vec![1; count], &vec![1.; count * 16]));
        }
    }
}
