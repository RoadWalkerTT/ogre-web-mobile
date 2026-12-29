//! Reuse the WebGPU driver's recorded index, binding and draw commands.
//! Keep camera, transforms, material values and lighting live in the same
//! buffers. Replacing any referenced GPU handle invalidates all bundles.
//! The scene still owns visibility, LOD and the exact sorted draw order.
use super::*;

// A command describes the final draw, after paint coalescing. Material IDs
// can change while the command stays identical (e.g. a different shirt).
#[derive(PartialEq, Eq)]
struct Command {
    mesh: u32,
    first: u32,
    end: u32,
    slot: usize,
    textures: MaterialTextureKey,
    painted: bool,
    casts: bool,
}

#[derive(Default, PartialEq, Eq)]
struct Plan {
    commands: Vec<Command>,
    shadow_tiles: usize,
    // The bundle captures the selected fragment pipeline. Colors and
    // directions are live uniform data, but a change of variant needs a new plan.
    three_directional: bool,
    coated: bool,
}

impl Plan {
    fn collect(
        &mut self,
        batches: &[InstancedBatch],
        materials: &[PbrMaterial],
        frame: &MaterialFrame,
        paint: &paint::Paint,
        shadow_tiles: usize,
    ) -> bool {
        self.commands.clear();
        self.shadow_tiles = shadow_tiles;
        // Single-sided opaque batches preserve queue order in both passes.
        // Bound command memory, particularly for continuously changing sets.
        if !(4..=4096).contains(&batches.len()) || frame.opaque.len() != batches.len() {
            return false;
        }
        for (i, batch) in batches.iter().enumerate() {
            if batch.skin_index != 0
                || materials
                    .get(batch.material_id.0 as usize)
                    .is_some_and(|mat| !matches!(mat.alpha_mode, AlphaMode::Opaque))
            {
                return false;
            }
            let merged = paint.end(i);
            if merged == Some(0) || batch.instance_count == 0 {
                continue;
            }
            let slot = frame.batch_slot[i];
            self.commands.push(Command {
                mesh: batch.mesh_id.0,
                first: batch.first_instance,
                end: merged.unwrap_or(batch.first_instance + batch.instance_count),
                slot,
                textures: frame.keys[slot],
                painted: merged.is_some(),
                casts: batch.cast_shadows,
            });
        }
        self.commands.len() >= 4
    }
}

pub(super) struct Recorded {
    pub scene: Option<wgpu::RenderBundle>,
    pub shadows: Vec<wgpu::RenderBundle>,
    pub draws: u32,
    pub casters: u32,
}

/// Bundle policy applies only to eligible opaque WebGPU passes. Other
/// pipelines always encode directly, regardless of the chosen policy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BundlePolicy {
    #[default]
    Adaptive,
    Direct,
    Shadows,
    Full,
}

impl BundlePolicy {
    // Amortise recording over a continuous run of unchanged draws. Small
    // lists and frequently edited layouts rarely repay four recordings.
    fn select(self, draws: usize, cascades: usize, repeats: u16) -> Self {
        if repeats == 0 {
            return Self::Direct;
        }
        match self {
            Self::Adaptive if draws >= 64 && repeats >= 3 => Self::Full,
            Self::Adaptive if draws >= 16 && cascades >= 2 && repeats >= 12 => Self::Shadows,
            Self::Adaptive => Self::Direct,
            Self::Shadows if cascades == 0 => Self::Direct,
            _ => self,
        }
    }
}

#[derive(Default)]
pub(super) struct Cache {
    policy: BundlePolicy,
    repeats: u16,
    previous: Plan,
    current: Plan,
    pub ready: Option<Recorded>,
}

impl Cache {
    pub fn invalidate(&mut self) {
        self.previous.commands.clear();
        self.repeats = 0;
        self.ready = None;
    }

    // Avoid recording when camera motion or culling changes the list every
    // frame. Draw directly on the first frame with a new layout.
    fn stable(&mut self) -> bool {
        if self.previous == self.current {
            self.repeats = self.repeats.saturating_add(1);
            return true;
        }
        self.ready = None;
        self.repeats = 0;
        std::mem::swap(&mut self.previous, &mut self.current);
        false
    }
}

impl PbrRenderer {
    /// Choose a command reuse policy. Changes take effect next frame.
    pub fn set_bundle_policy(&mut self, policy: BundlePolicy) -> bool {
        if self.backend != BackendKind::WebGpu {
            return false;
        }
        if self.bundles.policy != policy {
            self.bundles.invalidate();
            self.bundles.policy = policy;
        }
        true
    }

    pub(super) fn prepare_bundles(
        &mut self,
        batches: &[InstancedBatch],
        materials: &[PbrMaterial],
        shadow_tiles: usize,
        three_directional: bool,
    ) {
        if self.backend != BackendKind::WebGpu || self.bundles.policy == BundlePolicy::Direct {
            return;
        }
        // Independent per-cascade exclusions require a distinct draw list.
        if (self.bundles.policy == BundlePolicy::Adaptive && batches.len() < 16)
            || self.shadow_extent.is_some()
            || !self.bundles.current.collect(
                batches,
                materials,
                &self.material_frame,
                &self.paint,
                shadow_tiles,
            )
        {
            self.bundles.invalidate();
            return;
        }
        self.bundles.current.three_directional = three_directional;
        self.bundles.current.coated = three_directional && self.material_frame.coated[0];
        if !self.bundles.stable() || self.bundles.ready.is_some() {
            return;
        }
        let plan = &self.bundles.previous;
        let policy =
            self.bundles
                .policy
                .select(plan.commands.len(), shadow_tiles, self.bundles.repeats);
        if policy == BundlePolicy::Direct {
            return;
        }
        // Missing meshes follow the ordinary path, including its skip logic.
        if !plan.commands.iter().all(|cmd| {
            self.gpu_meshes
                .get(&cmd.mesh)
                .is_some_and(|m| m.index_count != 0)
        }) {
            return;
        }
        let scene = (policy == BundlePolicy::Full).then(|| self.record_draws(plan, None));
        let shadows = (0..shadow_tiles)
            .map(|i| self.record_draws(plan, Some(i)))
            .collect();
        self.bundles.ready = Some(Recorded {
            scene,
            shadows,
            draws: plan.commands.len() as u32,
            casters: plan.commands.iter().filter(|c| c.casts).count() as u32,
        });
    }

    fn record_draws(&self, plan: &Plan, tile: Option<usize>) -> wgpu::RenderBundle {
        let colors = [Some(self.scene_color_format)];
        let depth_only = tile.is_some();
        let label = Some(if depth_only {
            "OgreWM cascade draws"
        } else {
            "OgreWM opaque draws"
        });
        let mut encoder =
            self.device
                .create_render_bundle_encoder(&wgpu::RenderBundleEncoderDescriptor {
                    label,
                    color_formats: if depth_only { &[] } else { &colors },
                    depth_stencil: Some(wgpu::RenderBundleDepthStencil {
                        format: if depth_only {
                            SHADOW_FORMAT
                        } else {
                            DEPTH_FORMAT
                        },
                        depth_read_only: false,
                        stencil_read_only: true,
                    }),
                    sample_count: if depth_only {
                        1
                    } else {
                        self.active_msaa_samples
                    },
                    multiview: None,
                });
        encoder.set_vertex_buffer(1, self.instance_buffer.slice(..));
        if let Some(i) = tile {
            encoder.set_pipeline(&self.shadow_pipeline);
            encoder.set_bind_group(
                0,
                &self.shadow_bind_group,
                &[i as u32 * self.shadow_cascade_stride as u32, 0],
            );
        } else {
            encoder.set_bind_group(0, &self.frame_bind_group, &[0]);
        }
        let mut bound_mesh = None;
        let mut bound_slot = None;
        let mut painted = None;
        for cmd in &plan.commands {
            if depth_only {
                if !cmd.casts {
                    continue;
                }
            } else {
                if bound_slot != Some(cmd.slot) {
                    let group = &self.material_bind_group_cache[&cmd.textures];
                    encoder.set_bind_group(
                        1,
                        group,
                        &[cmd.slot as u32 * self.material_stride as u32],
                    );
                    bound_slot = Some(cmd.slot);
                }
                if painted != Some(cmd.painted) {
                    encoder.set_pipeline(if cmd.painted {
                        self.paint_pipeline.as_ref().unwrap()
                    } else {
                        self.pbr_pipeline
                            .surface(&self.device, plan.three_directional, plan.coated)
                    });
                    painted = Some(cmd.painted);
                }
            }
            let mesh = &self.gpu_meshes[&cmd.mesh];
            if bound_mesh != Some(cmd.mesh) {
                encoder.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
                let indices = if depth_only {
                    mesh.shadow_indices()
                } else {
                    &mesh.index_buffer
                };
                encoder.set_index_buffer(indices.slice(..), mesh.format);
                bound_mesh = Some(cmd.mesh);
            }
            encoder.draw_indexed(0..mesh.index_count, 0, cmd.first..cmd.end);
        }
        encoder.finish(&wgpu::RenderBundleDescriptor { label })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytemuck::Zeroable;
    use ogre_core::{MaterialId, MeshId, Vec3};

    #[test]
    fn policy_respects_pass_size_churn_and_overrides() {
        use BundlePolicy::*;
        assert_eq!(Adaptive.select(10, 3, 600), Direct);
        assert_eq!(Adaptive.select(31, 3, 11), Direct);
        assert_eq!(Adaptive.select(31, 3, 12), Shadows);
        assert_eq!(Adaptive.select(31, 0, 15), Direct);
        assert_eq!(Adaptive.select(64, 3, 2), Direct);
        assert_eq!(Adaptive.select(64, 3, 3), Full);
        assert_eq!(Full.select(31, 3, 0), Direct);
        assert_eq!(Full.select(10, 3, 1), Full);
        assert_eq!(Shadows.select(128, 0, 1), Direct);
        assert_eq!(Direct.select(512, 3, 600), Direct);
    }

    #[test]
    fn light_variant_is_part_of_the_recorded_command_key() {
        let mut cache = Cache::default();
        for (three, stable) in [
            (false, false),
            (false, true),
            (true, false),
            (true, true),
            (false, false),
        ] {
            assert!(collect(
                &mut cache.current,
                &batches(),
                PbrMaterial::default(),
                3
            ));
            cache.current.three_directional = three;
            assert_eq!(cache.stable(), stable);
            assert_eq!(cache.previous.three_directional, three);
        }
    }

    #[test]
    fn coating_flips_invalidate_recorded_pipelines() {
        let mut cache = Cache::default();
        for (coated, stable) in [
            (false, false),
            (false, true),
            (true, false),
            (true, true),
            (false, false),
        ] {
            assert!(collect(
                &mut cache.current,
                &batches(),
                PbrMaterial::default(),
                3
            ));
            cache.current.three_directional = true;
            cache.current.coated = coated;
            assert_eq!(cache.stable(), stable);
        }
    }

    #[test]
    fn changing_layout_resets_the_observation_window() {
        let mut cache = Cache::default();
        assert!(collect(
            &mut cache.current,
            &batches(),
            PbrMaterial::default(),
            3
        ));
        assert!(!cache.stable());
        for _ in 0..15 {
            assert!(collect(
                &mut cache.current,
                &batches(),
                PbrMaterial::default(),
                3
            ));
            assert!(cache.stable());
        }
        assert_eq!(cache.repeats, 15);
        cache.current.commands[1].casts = false;
        assert!(!cache.stable());
        assert_eq!(cache.repeats, 0);
    }

    fn batches() -> [InstancedBatch; 5] {
        std::array::from_fn(|i| InstancedBatch {
            mesh_id: MeshId(i as u32),
            material_id: MaterialId(0),
            skin_index: 0,
            cast_shadows: true,
            first_instance: i as u32,
            instance_count: 1,
        })
    }

    fn collect(
        plan: &mut Plan,
        batches: &[InstancedBatch],
        mat: PbrMaterial,
        tiles: usize,
    ) -> bool {
        let mut frame = MaterialFrame::default();
        let stride = align_up(size_of::<MaterialUniform>() as u64, 256) as usize;
        let mats = [mat, PbrMaterial::default()];
        let _ = frame.prepare(batches, &mats, &[], Vec3::ZERO, stride);
        let mut paint = paint::Paint::default();
        paint.rigid.insert(0, ogre_core::Vec3::ONE);
        paint.prepare(
            &frame,
            stride,
            batches,
            &mats,
            &mut [StreamInstance::zeroed(); 5],
            &HashMap::new(),
        );
        plan.collect(batches, &mats, &frame, &paint, tiles)
    }

    #[test]
    fn recording_reuses_buffer_writes_but_never_stale_bindings_or_ranges() {
        let mut cache = Cache::default();
        let mut batches = batches();
        let mut material = PbrMaterial::default();
        let mut check = |batches: &[InstancedBatch], material: &PbrMaterial, tiles| {
            assert!(collect(
                &mut cache.current,
                batches,
                material.clone(),
                tiles
            ));
            cache.stable()
        };
        assert!(!check(&batches, &material, 3));
        material.base_color = [0.3; 4];
        assert!(check(&batches, &material, 3));
        material.normal_texture = Some(1);
        assert!(!check(&batches, &material, 3));
        assert!(check(&batches, &material, 3));
        batches[2].cast_shadows = false;
        assert!(!check(&batches, &material, 3));
        batches[2].mesh_id = MeshId(7);
        assert!(!check(&batches, &material, 3));
        batches[3].first_instance = 4;
        assert!(!check(&batches, &material, 3));
        batches[3].instance_count = 0;
        assert!(!check(&batches, &material, 3));
        assert!(!check(&batches, &material, 4));
        assert!(check(&batches, &material, 4));
        cache.invalidate();
        assert!(collect(&mut cache.current, &batches, material, 4));
        assert!(!cache.stable());
    }

    #[test]
    fn painted_draw_ranges_and_direct_fallbacks() {
        let mut plan = Plan::default();
        let mut batches = batches();
        batches[1].mesh_id = MeshId(0);
        batches[1].material_id = MaterialId(1);
        assert!(collect(&mut plan, &batches, PbrMaterial::default(), 0));
        assert_eq!(plan.commands.len(), 4);
        assert!(plan.commands[0].painted);
        assert_eq!(plan.commands[0].end, 2);
        for mat in [
            PbrMaterial {
                alpha_mode: AlphaMode::Blend,
                ..Default::default()
            },
            PbrMaterial {
                alpha_mode: AlphaMode::Mask { cutoff: 0.5 },
                ..Default::default()
            },
            PbrMaterial {
                double_sided: true,
                ..Default::default()
            },
        ] {
            assert!(!collect(&mut plan, &batches, mat, 3));
        }
        batches[4].skin_index = 1;
        assert!(!collect(&mut plan, &batches, PbrMaterial::default(), 3));
        assert!(!collect(
            &mut plan,
            &batches[..3],
            PbrMaterial::default(),
            3
        ));
    }
}
