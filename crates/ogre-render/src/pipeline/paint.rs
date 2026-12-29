//! Coalesce adjacent rigid opaque draws without reordering instances. Their
//! material uniforms must be byte-identical except for base RGBA. The rigid
//! mesh has no morph displacements, so its first four unused blend weights
//! can carry the original full-precision color without changing the ABI.
use super::*;

#[derive(Default)]
pub(super) struct Paint {
    pub rigid: HashMap<u32, ogre_core::Vec3>,
    // None for ordinary draws, Some(end) for the leader, Some(0) to skip.
    ends: Vec<Option<u32>>,
}

impl Paint {
    pub fn end(&self, index: usize) -> Option<u32> {
        self.ends.get(index).copied().flatten()
    }

    pub fn prepare(
        &mut self,
        frame: &MaterialFrame,
        stride: usize,
        batches: &[InstancedBatch],
        materials: &[PbrMaterial],
        instances: &mut [StreamInstance],
        weights: &HashMap<u32, [f32; 12]>,
    ) {
        self.ends.clear();
        if self.rigid.is_empty() || batches.len() < 2 {
            return;
        }
        // External callers may provide overlapping ranges, in which case
        // no row can be repurposed safely.
        let mut end = 0;
        for b in batches {
            let Some(next) = b.first_instance.checked_add(b.instance_count) else {
                return;
            };
            if b.first_instance < end || next as usize > instances.len() {
                return;
            }
            end = next;
        }

        let eligible = |b: &InstancedBatch| {
            b.skin_index == 0
                && b.instance_count != 0
                && self.rigid.contains_key(&b.mesh_id.0)
                && !weights.contains_key(&b.mesh_id.0)
                && materials.get(b.material_id.0 as usize).is_some_and(|m| {
                    !m.double_sided
                        && matches!(m.alpha_mode, AlphaMode::Opaque)
                        && m.regions.is_none()
                })
        };
        let suffix = |slot: usize| {
            let offset = slot * stride;
            &frame.uniforms[offset + size_of::<[f32; 4]>()..offset + size_of::<MaterialUniform>()]
        };
        let mut i = 0;
        while i < batches.len() {
            let first = &batches[i];
            if !eligible(first) {
                i += 1;
                continue;
            }
            let slot = frame.batch_slot[i];
            let mut end = first.first_instance + first.instance_count;
            let mut j = i + 1;
            while let Some(b) = batches.get(j) {
                let next = frame.batch_slot[j];
                if b.mesh_id != first.mesh_id
                    || b.cast_shadows != first.cast_shadows
                    || end != b.first_instance
                    || !eligible(b)
                    || frame.keys[slot] != frame.keys[next]
                    || suffix(slot) != suffix(next)
                {
                    break;
                }
                end += b.instance_count;
                j += 1;
            }
            if j > i + 1 {
                self.ends.resize(j, None);
                self.ends[i] = Some(end);
                self.ends[i + 1..j].fill(Some(0));
                for b in &batches[i..j] {
                    let color = materials[b.material_id.0 as usize].base_color;
                    let rows = b.first_instance..b.first_instance + b.instance_count;
                    for row in &mut instances[rows.start as usize..rows.end as usize] {
                        row.blend[..4].copy_from_slice(&color);
                    }
                }
            }
            i = j;
        }
    }
}

// Native apps can opt in independently of skinning and attachment precision.
// Keep the original web policy and exclude other backends until validated.
pub(super) fn enabled(backend: BackendKind) -> bool {
    matches!(backend, BackendKind::WebGpu | BackendKind::WebGl2)
        || (cfg!(feature = "native-paint")
            && matches!(backend, BackendKind::Metal | BackendKind::Vulkan))
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytemuck::Zeroable;
    use ogre_core::{MaterialId, MeshId};

    #[test]
    fn native_paint_is_explicit_and_backend_scoped() {
        assert!(enabled(BackendKind::WebGpu));
        assert!(enabled(BackendKind::WebGl2));
        for backend in [BackendKind::Metal, BackendKind::Vulkan] {
            assert_eq!(enabled(backend), cfg!(feature = "native-paint"));
        }
        assert!(!enabled(BackendKind::Dx12));
        assert!(!enabled(BackendKind::Other));
    }

    fn batch(first: u32, count: u32, slot: u32) -> InstancedBatch {
        InstancedBatch {
            mesh_id: MeshId(0),
            material_id: MaterialId(slot),
            skin_index: 0,
            cast_shadows: true,
            first_instance: first,
            instance_count: count,
        }
    }

    fn prepare(
        plan: &mut Paint,
        batches: &[InstancedBatch],
        materials: &[PbrMaterial],
        weights: &HashMap<u32, [f32; 12]>,
    ) -> [StreamInstance; 6] {
        let mut frame = MaterialFrame::default();
        let stride = align_up(size_of::<MaterialUniform>() as u64, 256) as usize;
        let mut stream = [StreamInstance::zeroed(); 6];
        let _ = frame.prepare(batches, materials, &[], ogre_core::Vec3::ZERO, stride);
        plan.prepare(&frame, stride, batches, materials, &mut stream, weights);
        stream
    }

    #[test]
    fn instanced_colors_preserve_exact_base_factors_and_runs() {
        let mut plan = Paint::default();
        plan.rigid.insert(0, ogre_core::Vec3::ONE);
        let mut materials = [PbrMaterial::default(), PbrMaterial::default()];
        materials[1].base_color = [0.034567, 0.68132, 1.125, 0.729];
        let batches = [
            batch(0, 2, 0),
            batch(2, 1, 1),
            batch(3, 1, 0),
            batch(5, 1, 1),
        ];
        let stream = prepare(&mut plan, &batches, &materials, &HashMap::new());
        assert_eq!(plan.end(0), Some(4));
        assert_eq!(plan.end(1), Some(0));
        assert_eq!(plan.end(2), Some(0));
        assert_eq!(plan.end(3), None);
        for (i, row) in stream.iter().enumerate().take(4) {
            assert_eq!(row.blend[..4], materials[usize::from(i == 2)].base_color);
            assert_eq!(row.blend[4..], [0.; 8]);
        }
        assert_eq!(stream[5].blend, [0.; 12]);
        materials[1].base_color[0] = 0.6;
        let stream = prepare(&mut plan, &batches, &materials, &HashMap::new());
        assert_eq!(stream[2].blend[0], 0.6);
        // Disabling eligibility must also clear the previous plan.
        let stream = prepare(
            &mut plan,
            &batches,
            &materials,
            &HashMap::from([(0, [0.; 12])]),
        );
        assert!(plan.ends.is_empty());
        assert_eq!(stream[2].blend, [0.; 12]);
    }

    #[test]
    fn incompatible_materials_or_ranges_keep_original_draws() {
        let mut plan = Paint::default();
        plan.rigid.insert(0, ogre_core::Vec3::ONE);
        let batches = [batch(0, 2, 0), batch(2, 2, 1)];
        let mut check = |batches: &[InstancedBatch], mat| {
            let rows = prepare(
                &mut plan,
                batches,
                &[PbrMaterial::default(), mat],
                &HashMap::new(),
            );
            assert!(plan.ends.is_empty());
            assert!(rows.iter().all(|row| row.blend == [0.; 12]));
        };
        for edit in [
            PbrMaterial {
                alpha_mode: AlphaMode::Mask { cutoff: 0.5 },
                ..Default::default()
            },
            PbrMaterial {
                alpha_mode: AlphaMode::Blend,
                ..Default::default()
            },
            PbrMaterial {
                regions: Some([[1.; 4]; 4]),
                ..Default::default()
            },
            PbrMaterial {
                base_color_texture: Some(3),
                ..Default::default()
            },
            PbrMaterial {
                double_sided: true,
                ..Default::default()
            },
            PbrMaterial {
                normal_scale: 0.75,
                ..Default::default()
            },
            PbrMaterial {
                unlit: true,
                ..Default::default()
            },
        ] {
            check(&batches, edit);
        }
        for next in [
            InstancedBatch {
                mesh_id: MeshId(1),
                ..batches[1]
            },
            InstancedBatch {
                skin_index: 1,
                ..batches[1]
            },
            InstancedBatch {
                cast_shadows: false,
                ..batches[1]
            },
            batch(0, 1, 1),
            batch(3, 1, 1),
            batch(2, 5, 1),
        ] {
            check(&[batches[0], next], PbrMaterial::default());
        }
    }

    #[test]
    fn validate_instanced_color_pipeline_on_gpu() {
        use crate::renderer::WgpuContext;
        let ctx = match pollster::block_on(WgpuContext::initialize(&RenderConfig::default(), None))
        {
            Ok(c) => c,
            Err(error) => {
                assert!(
                    std::env::var_os("OGRE_REQUIRE_GPU_TESTS").is_none(),
                    "{error}"
                );
                return;
            }
        };
        ctx.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = ctx
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: None,
                source: wgpu::ShaderSource::Wgsl(
                    format!(
                        "{}\n{}",
                        PBR_WGSL_SOURCE,
                        include_str!("../shaders/paint.wgsl")
                    )
                    .into(),
                ),
            });
        let (vertices, instances) = stream_layouts();
        let _ = ctx
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: None,
                layout: None,
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs_painted"),
                    buffers: &[vertices, instances],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("fs_painted"),
                    targets: &[Some(wgpu::TextureFormat::Rgba8Unorm.into())],
                    compilation_options: Default::default(),
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview: None,
                cache: None,
            });
        let error = pollster::block_on(ctx.device.pop_error_scope());
        assert!(error.is_none(), "{error:?}");
    }
}
