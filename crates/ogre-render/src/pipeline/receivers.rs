//! Skip drawing the nearest directional tile only if the entire rigid
//! scene is beyond its last sample. Include non-casters in the proof.
//! The first cross-fade is *before* split 0. Subsequent PCF samples are
//! clamped one texel inside their own tile, even with linear comparison.
use super::*;
use ogre_core::Vec3;

impl PbrRenderer {
    /// Enabled by default. Disable for diagnostics or a complete atlas capture.
    pub fn set_shadow_receiver_culling(&mut self, enabled: bool) {
        if self.receiver_culling != enabled {
            self.receiver_culling = enabled;
            self.retained.valid = false;
        }
    }
}

// Stored in Paint::rigid so writes to any alias, removal, replacement and
// garbage collection all invalidate the proof with the existing rigid flag.
// An origin-centred box also conservatively handles off-centre geometry.
pub(super) fn rigid_extent(mesh: &MeshData) -> Option<Vec3> {
    if !mesh.tangents.is_empty() || !mesh.morph_targets.is_empty() || mesh.vertices.is_empty() {
        return None;
    }
    mesh.vertices.iter().try_fold(Vec3::ZERO, |extent, v| {
        let p = Vec3::from_array(v.position);
        (v.weights == [0.; 4] && p.is_finite()).then(|| extent.max(p.abs()))
    })
}

pub(super) fn beyond_near(
    paint: &paint::Paint,
    batches: &[InstancedBatch],
    instances: &[InstanceData],
    materials: &[PbrMaterial],
    weights: &HashMap<u32, [f32; 12]>,
    camera: &CameraUniform,
) -> bool {
    if paint.rigid.is_empty()
        || batches.is_empty()
        || !rigid::orthographic_rows(camera)
        || !Mat4::from_cols_array_2d(&camera.view_proj).is_finite()
    {
        return false;
    }
    let eye = Vec3::from_slice(&camera.camera_pos);
    let forward = Vec3::from_slice(&camera.camera_forward);
    let axes = forward.abs();
    let split = camera.cascade_splits[0];
    if !eye.is_finite() || !forward.is_finite() || !split.is_finite() || split <= 0. {
        return false;
    }
    for batch in batches {
        let id = batch.mesh_id.0;
        let Some(&extent) = paint.rigid.get(&id) else {
            return false;
        };
        if batch.skin_index != 0
            || weights.contains_key(&id)
            || !materials
                .get(batch.material_id.0 as usize)
                .is_some_and(|m| !m.double_sided && matches!(m.alpha_mode, AlphaMode::Opaque))
        {
            return false;
        }
        let Some(end) = batch.first_instance.checked_add(batch.instance_count) else {
            return false;
        };
        let Some(rows) = instances.get(batch.first_instance as usize..end as usize) else {
            return false;
        };
        for m in rows {
            if m.model_col0[3] != 0.
                || m.model_col1[3] != 0.
                || m.model_col2[3] != 0.
                || m.model_col3[3] != 1.
            {
                return false;
            }
            let center = Vec3::from_slice(&m.model_col3);
            let radius = Vec3::from_slice(&m.model_col0).abs() * extent.x
                + Vec3::from_slice(&m.model_col1).abs() * extent.y
                + Vec3::from_slice(&m.model_col2).abs() * extent.z;
            let nearest = (center - eye).dot(forward) - radius.dot(axes);
            // Leave extra room for GPU projection, perspective interpolation
            // and cancellation at large world coordinates. Negated success
            // also rejects non-finite products, including infinity times zero.
            let guard = 0.01 + (center.abs() + eye.abs() + radius).dot(Vec3::splat(0.001));
            if !(nearest.is_finite() && nearest > split + guard) {
                return false;
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytemuck::Zeroable;
    use ogre_core::{MaterialId, MeshId};

    fn camera() -> CameraUniform {
        let mut camera = CameraUniform::zeroed();
        camera.cascade_vp.fill(Mat4::IDENTITY.to_cols_array_2d());
        camera.view_proj = Mat4::IDENTITY.to_cols_array_2d();
        camera.camera_forward = [0., 0., -1., 0.];
        camera.cascade_splits = [8., 22., 55., 3.];
        camera
    }

    fn batch() -> InstancedBatch {
        InstancedBatch {
            mesh_id: MeshId(7),
            material_id: MaterialId(0),
            first_instance: 0,
            instance_count: 1,
            skin_index: 0,
            cast_shadows: true,
        }
    }

    fn cube() -> paint::Paint {
        let mut paint = paint::Paint::default();
        paint
            .rigid
            .insert(7, rigid_extent(&MeshData::unit_cube("unit")).unwrap());
        paint
    }

    fn row(depth: f32) -> InstanceData {
        InstanceData::from_cols_array_2d(
            Mat4::from_translation(Vec3::NEG_Z * depth).to_cols_array_2d(),
        )
    }

    #[test]
    fn conservative_receiver_bounds_include_off_centre_vertices() {
        let mut mesh = MeshData::unit_cube("cube");
        assert_eq!(rigid_extent(&mesh), Some(Vec3::splat(0.5)));
        mesh.vertices[0].position = [-1.5, 2., 7.];
        assert_eq!(rigid_extent(&mesh), Some(Vec3::new(1.5, 2., 7.)));
        mesh.vertices[1].position[2] = f32::NAN;
        assert!(rigid_extent(&mesh).is_none());
        mesh.vertices[1].position[2] = 0.;
        mesh.vertices[1].weights[0] = 1.;
        assert!(rigid_extent(&mesh).is_none());
    }

    #[test]
    fn near_split_and_non_casting_receivers_are_conservative() {
        let paint = cube();
        let test = |rows: &[InstanceData], camera: CameraUniform| {
            let mut batches = vec![batch()];
            if rows.len() > 1 {
                batches.push(InstancedBatch {
                    first_instance: 1,
                    cast_shadows: false,
                    ..batch()
                });
            }
            beyond_near(
                &paint,
                &batches,
                rows,
                &[PbrMaterial::default()],
                &HashMap::new(),
                &camera,
            )
        };
        let cam = camera();
        assert!(test(&[row(9.)], cam));
        assert!(test(&[row(11.), row(10.)], cam));
        for depth in [0., 7., 8., 8.5, 8.501, f32::NAN, f32::INFINITY] {
            assert!(!test(&[row(9.), row(depth)], cam));
        }
        let mut moved = cam;
        moved.camera_pos[2] = -1.;
        assert!(!test(&[row(9.)], moved));
        let mut tilted = row(10.);
        tilted.model_col0[2] = -4.;
        assert!(!test(&[tilted], cam));
        tilted.model_col0[2] = f32::NAN;
        assert!(!test(&[tilted], cam));
        let mut projection = row(12.);
        projection.model_col0[3] = 0.1;
        assert!(!test(&[projection], cam));
        let mut spot = cam;
        spot.spot_shadow_info[0] = 1.;
        assert!(!test(&[row(9.)], spot));
    }

    #[test]
    fn unknown_draws_deformation_and_transparency_require_the_full_atlas() {
        let paint = cube();
        let check = |b, material, weights| {
            beyond_near(&paint, &[b], &[row(20.)], &[material], &weights, &camera())
        };
        assert!(check(batch(), PbrMaterial::default(), HashMap::new()));
        for b in [
            InstancedBatch {
                mesh_id: MeshId(8),
                ..batch()
            },
            InstancedBatch {
                material_id: MaterialId(1),
                ..batch()
            },
            InstancedBatch {
                first_instance: u32::MAX,
                ..batch()
            },
            InstancedBatch {
                instance_count: 2,
                ..batch()
            },
            InstancedBatch {
                skin_index: 1,
                ..batch()
            },
        ] {
            assert!(!check(b, PbrMaterial::default(), HashMap::new()));
        }
        assert!(!check(
            batch(),
            PbrMaterial::default(),
            HashMap::from([(7, [0.; 12])])
        ));
        for material in [
            PbrMaterial {
                double_sided: true,
                ..Default::default()
            },
            PbrMaterial {
                alpha_mode: AlphaMode::Blend,
                ..Default::default()
            },
            PbrMaterial {
                alpha_mode: AlphaMode::Mask { cutoff: 0.5 },
                ..Default::default()
            },
        ] {
            assert!(!check(batch(), material, HashMap::new()));
        }
    }
}
