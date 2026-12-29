//! WebGL 2 rebases every instanced attribute on a first-instance change.
//! For a proven rigid frame the atlas needs only positions and transforms,
//! and the scene needs just one extra instance attribute for merged paint.
use super::*;

pub(super) struct Pipelines {
    pub shadow: wgpu::RenderPipeline,
    pub opaque: wgpu::RenderPipeline,
    pub painted: wgpu::RenderPipeline,
}

fn supported(backend: BackendKind, samples: u32) -> bool {
    samples == 1
        && (backend == BackendKind::WebGl2
            || cfg!(feature = "native-rigid")
                && matches!(backend, BackendKind::Metal | BackendKind::Vulkan))
}

fn eligible(
    batches: &[InstancedBatch],
    rigid: &HashMap<u32, ogre_core::Vec3>,
    weights: &HashMap<u32, [f32; 12]>,
) -> bool {
    !batches.is_empty()
        && batches.iter().all(|b| {
            b.skin_index == 0
                && rigid.contains_key(&b.mesh_id.0)
                && !weights.contains_key(&b.mesh_id.0)
        })
}

// A range write through a shared view can change the vertex weights or
// tangent data of every other mesh referencing this vertex buffer.
pub(super) fn invalidate_aliases<'a, T: PartialEq + 'a>(
    rigid: &mut HashMap<u32, ogre_core::Vec3>,
    written: &T,
    buffer: impl Fn(u32) -> Option<&'a T>,
) {
    rigid.retain(|&id, _| buffer(id).is_some_and(|resident| resident != written));
}

// White fallback albedo, ORM and emissive. A real normal texture is
// required. The extra region bit in the uniform also disqualifies a slot.
pub(super) const NORMAL_ONLY: u32 = 1 | 4 | 8;

fn normal_mapped_pair(frame: &MaterialFrame, lights: &LightArrayUniform) -> bool {
    frame.normal_only
        && !frame.coated[0]
        && lights.ambient_count[3] == 2.0
        && lights.lights[0].pos_type[3] == 0.0
        && lights.lights[1].pos_type[3] == 1.0
}

// Pack only if *all* draws will use one of these vertex shaders. Keep the
// translation column in place for sorting, instance comparisons and picking.
// Locations 5..7 now hold all 12 variable floats. Location 8 is unnecessary.
// Check the complete stream before writing, including negative zero.
fn pack_affine(rows: &mut [StreamInstance]) -> bool {
    if rows.is_empty()
        || rows.iter().any(|row| {
            let m = &row.transform;
            m.model_col0[3].to_bits() != 0
                || m.model_col1[3].to_bits() != 0
                || m.model_col2[3].to_bits() != 0
                || m.model_col3[3] != 1.0
        })
    {
        return false;
    }
    for row in rows {
        let m = &mut row.transform;
        m.model_col0[3] = m.model_col3[0];
        m.model_col1[3] = m.model_col3[1];
        m.model_col2[3] = m.model_col3[2];
    }
    true
}

// A perspective spot tile has no affine row. Check the actual uniform
// bytes before sharing an orthographic row between scene and shadow draws.
pub(super) fn orthographic_rows(camera: &CameraUniform) -> bool {
    camera.spot_shadow_info[0] == 0.
        && camera
            .cascade_vp
            .iter()
            .all(|m| m.map(|c| c[3].to_bits()) == [0, 0, 0, 1f32.to_bits()])
}

fn all_opaque(batches: &[InstancedBatch], materials: &[PbrMaterial]) -> bool {
    batches.iter().all(|b| {
        materials
            .get(b.material_id.0 as usize)
            .is_some_and(|m| !m.double_sided && matches!(m.alpha_mode, AlphaMode::Opaque))
    })
}

impl PbrRenderer {
    pub(super) fn prepare_rigid(
        &mut self,
        batches: &[InstancedBatch],
        materials: &[PbrMaterial],
        lights: &LightArrayUniform,
        camera: &CameraUniform,
    ) -> Option<usize> {
        self.rigid_affine = false;
        if !supported(self.backend, self.active_msaa_samples)
            || !eligible(batches, &self.paint.rigid, &self.blend_weights)
        {
            return None;
        }
        // A WebGL 2 surface always uses one sample. Only build these extra
        // programs if the scene actually qualifies for the reduced layouts.
        let pair = normal_mapped_pair(&self.material_frame, lights);
        self.rigid_affine = self.backend == BackendKind::WebGl2
            && orthographic_rows(camera)
            && all_opaque(batches, materials)
            && pack_affine(&mut self.stream_instances);
        let slot = usize::from(pair) + 2 * usize::from(self.rigid_affine);
        if self.rigid_pipelines[slot].is_none() {
            let shadow = self.rigid_pipelines[slot ^ 1]
                .as_ref()
                .map(|p| p.shadow.clone());
            self.rigid_pipelines[slot] = Some(Box::new(Pipelines::new(
                self,
                pair,
                self.rigid_affine,
                shadow,
            )));
        }
        Some(slot)
    }
}

#[derive(Clone, Copy)]
enum Variant {
    Shadow,
    Opaque,
    Painted,
}

impl Variant {
    fn entry(self, affine: bool) -> &'static str {
        if affine {
            return match self {
                Self::Shadow => "vs_affine_shadow",
                Self::Opaque => "vs_affine",
                Self::Painted => "vs_affine_painted",
            };
        }
        match self {
            Self::Shadow => "vs_rigid_shadow",
            Self::Opaque => "vs_rigid",
            Self::Painted => "vs_rigid_painted",
        }
    }

    fn layouts(self, affine: bool) -> [wgpu::VertexBufferLayout<'static>; 2] {
        const VERTEX: [wgpu::VertexAttribute; 4] = {
            let mut attrs =
                wgpu::vertex_attr_array![0=>Float32x3, 1=>Float32x3, 2=>Float32x2, 9=>Float32x4];
            attrs[3].offset = std::mem::offset_of!(StreamVertex, color) as u64;
            attrs
        };
        let (mut vertex, mut instance) = stream_layouts();
        vertex.attributes = match self {
            Self::Shadow => &VERTEX[..1],
            _ => &VERTEX,
        };
        const AFFINE_PAINT: [wgpu::VertexAttribute; 4] = {
            let mut attrs =
                wgpu::vertex_attr_array![5=>Float32x4,6=>Float32x4,7=>Float32x4,12=>Float32x4];
            attrs[3].offset = std::mem::offset_of!(StreamInstance, blend) as u64;
            attrs
        };
        instance.attributes = match (self, affine) {
            (Self::Painted, true) => &AFFINE_PAINT,
            (_, true) => &instance.attributes[..3],
            (Self::Painted, false) => &instance.attributes[..5],
            (_, false) => &instance.attributes[..4],
        };
        [vertex, instance]
    }
}

// WebGL translates the complete module before pipeline creation, so
// specialize ordinary WGSL constants. Light parameters and UVs stay live.
fn sources(pair: bool, backend: BackendKind) -> [String; 2] {
    let mut sources = [
        [SHADOW_WGSL_SOURCE, include_str!("rigid_shadow.wgsl")].join("\n"),
        [
            PBR_WGSL_SOURCE,
            include_str!("../shaders/paint.wgsl"),
            include_str!("rigid.wgsl"),
        ]
        .join("\n"),
    ];
    if pair {
        sources[1] = sources[1]
            .replacen("const COATED: bool = true;", "const COATED: bool = false;", 1)
            .replacen("const FIXED_MAPS: u32 = 256u;", &format!("const FIXED_MAPS: u32 = {NORMAL_ONLY}u;"), 1)
            .replacen("let light_count = select(u32(clamp(u_lights.ambient_count.w, 0.0, 4.0)), FIXED_SUNS, FIXED_SUNS != 0u);", "let light_count = 2u;", 1)
            .replacen("let is_directional = FIXED_SUNS != 0u || light.pos_type.w < 0.5;", "let is_directional = i == 0u;", 1)
            .replacen("let is_spot = FIXED_SUNS == 0u && light.pos_type.w > 1.5;", "let is_spot = false;", 1);
        if backend == BackendKind::WebGl2 {
            if let Some(expanded) = lighting::expand_fixed_lights(&sources[1], 2) {
                sources[1] = expanded;
            }
        }
    }
    sources
}

impl Pipelines {
    fn new(
        renderer: &PbrRenderer,
        pair: bool,
        affine: bool,
        shared_shadow: Option<wgpu::RenderPipeline>,
    ) -> Self {
        let device = &renderer.device;
        let shadow = &renderer.shadow_bind_group_layout;
        let frame = &renderer.frame_bind_group_layout;
        let material = &renderer.material_bind_group_layout;
        let format = renderer.scene_color_format;
        let [depth_shader, scene_shader] = sources(pair, renderer.backend).map(|source| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("OgreWM rigid scene"),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            })
        });
        let layout = |bind_group_layouts: &[&wgpu::BindGroupLayout]| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("OgreWM rigid scene"),
                bind_group_layouts,
                push_constant_ranges: &[],
            })
        };
        let shadow_layout = layout(&[shadow]);
        let scene_layout = layout(&[frame, material]);
        let targets = [Some(wgpu::ColorTargetState {
            format,
            blend: Some(wgpu::BlendState::REPLACE),
            write_mask: wgpu::ColorWrites::ALL,
        })];
        let build = |variant: Variant| {
            let depth = matches!(variant, Variant::Shadow);
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(variant.entry(affine)),
                layout: Some(if depth { &shadow_layout } else { &scene_layout }),
                vertex: wgpu::VertexState {
                    module: if depth { &depth_shader } else { &scene_shader },
                    entry_point: Some(variant.entry(affine)),
                    buffers: &variant.layouts(affine),
                    compilation_options: Default::default(),
                },
                fragment: (!depth).then_some(wgpu::FragmentState {
                    module: &scene_shader,
                    entry_point: Some(if matches!(variant, Variant::Painted) {
                        "fs_painted"
                    } else {
                        "fs_unmasked"
                    }),
                    targets: &targets,
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    cull_mode: Some(if depth {
                        wgpu::Face::Front
                    } else {
                        wgpu::Face::Back
                    }),
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: if depth { SHADOW_FORMAT } else { DEPTH_FORMAT },
                    depth_write_enabled: true,
                    depth_compare: wgpu::CompareFunction::Less,
                    stencil: Default::default(),
                    bias: if depth {
                        wgpu::DepthBiasState {
                            constant: 2,
                            slope_scale: 2.0,
                            clamp: 0.0,
                        }
                    } else {
                        Default::default()
                    },
                }),
                multisample: Default::default(),
                multiview: None,
                cache: None,
            })
        };
        Self {
            shadow: shared_shadow.unwrap_or_else(|| build(Variant::Shadow)),
            opaque: build(Variant::Opaque),
            painted: build(Variant::Painted),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ogre_core::{MaterialId, MeshId};

    fn batch(id: u32) -> InstancedBatch {
        InstancedBatch {
            mesh_id: MeshId(id),
            material_id: MaterialId(1),
            skin_index: 0,
            cast_shadows: true,
            first_instance: id,
            instance_count: 1,
        }
    }

    #[test]
    fn only_wholly_rigid_webgl_frames_use_reduced_layouts() {
        let rigid = HashMap::from([1, 3].map(|id| (id, ogre_core::Vec3::ONE)));
        let mut weights = HashMap::new();
        assert!(supported(BackendKind::WebGl2, 1));
        assert!(!supported(BackendKind::WebGpu, 1));
        for api in [BackendKind::Vulkan, BackendKind::Metal] {
            assert_eq!(supported(api, 1), cfg!(feature = "native-rigid"));
            assert!(!supported(api, 4));
        }
        let mut list = [batch(1), batch(3)];
        assert!(eligible(&list, &rigid, &weights));
        assert!(!eligible(&[], &rigid, &weights));
        list[1].skin_index = 1;
        assert!(!eligible(&list, &rigid, &weights));
        list[1] = batch(2);
        assert!(!eligible(&list, &rigid, &weights));
        list[1] = batch(3);
        weights.insert(3, [0.; 12]);
        assert!(!eligible(&list, &rigid, &weights));
    }

    #[test]
    fn a_write_through_an_unclassified_alias_invalidates_every_rigid_view() {
        let buffers = HashMap::from([(1, 41), (2, 41), (3, 41), (4, 42)]);
        let mut rigid = HashMap::from([1, 3, 4].map(|id| (id, ogre_core::Vec3::ONE)));
        invalidate_aliases(&mut rigid, &buffers[&2], |id| buffers.get(&id));
        assert_eq!(rigid, HashMap::from([(4, ogre_core::Vec3::ONE)]));
        assert!(!eligible(&[batch(1)], &rigid, &HashMap::new()));
    }

    #[test]
    fn rigid_pair_observes_changes_to_resident_slots_and_lights() {
        let mut lights =
            LightArrayUniform::from_scene(&[], ogre_core::Vec3::ZERO, &Default::default());
        lights.ambient_count[3] = 2.;
        lights.lights[1].pos_type[3] = 1.;
        let mut frame = MaterialFrame::default();
        let mut list = [batch(1), batch(2)];
        list[1].material_id = MaterialId(0);
        let mut materials = [PbrMaterial::default(), PbrMaterial::default()];
        for m in &mut materials {
            m.normal_texture = Some(1);
        }
        let mut check = |materials: &[PbrMaterial], lights: &LightArrayUniform| {
            frame.prepare(&list, materials, &[], ogre_core::Vec3::ZERO, 512);
            normal_mapped_pair(&frame, lights)
        };
        assert!(check(&materials, &lights));
        assert!(!check(&materials[..1], &lights));
        materials[0].base_color_texture = Some(2);
        assert!(!check(&materials, &lights));
        materials[0].base_color_texture = None;
        materials[1].clearcoat = 0.25;
        assert!(!check(&materials, &lights));
        materials[1].clearcoat = 0.;
        assert!(check(&materials, &lights));
        lights.lights[1].pos_type[3] = 2.;
        assert!(!check(&materials, &lights));
        lights.lights[1].pos_type[3] = 1.;
        lights.ambient_count[3] = 3.;
        assert!(!check(&materials, &lights));
        lights.ambient_count[3] = 2.;
        assert!(check(&materials, &lights));
        let source = &sources(true, BackendKind::WebGl2)[1];
        assert_eq!(source.matches("let light = u_lights.lights[i];").count(), 2);
        assert!(source.contains("let i = 0u;"));
        assert!(source.contains("let i = 1u;"));
        assert!(!source.contains("if (i >= light_count)"));
        for (pair, backend) in [
            (false, BackendKind::WebGl2),
            (true, BackendKind::Metal),
            (true, BackendKind::Vulkan),
        ] {
            assert!(sources(pair, backend)[1].contains("if (i >= light_count)"));
        }
        for marker in [
            "let light_count = 2u;",
            "let is_directional = i == 0u;",
            "let is_spot = false;",
            "const COATED: bool = false;",
            "const FIXED_MAPS: u32 = 13u;",
        ] {
            assert!(source.contains(marker));
        }
        use wgpu::naga::{self, valid};
        let module = naga::front::wgsl::parse_str(source).unwrap();
        valid::Validator::new(valid::ValidationFlags::all(), valid::Capabilities::empty())
            .validate(&module)
            .unwrap();
    }

    #[test]
    fn shader_inputs_are_exact_subsets_of_the_full_streams() {
        use wgpu::naga::{self, valid, Binding, TypeInner};
        let modules = sources(false, BackendKind::WebGl2).map(|source| {
            let module = naga::front::wgsl::parse_str(&source).unwrap();
            valid::Validator::new(valid::ValidationFlags::all(), valid::Capabilities::empty())
                .validate(&module)
                .unwrap();
            module
        });
        let (vertex, instance) = stream_layouts();
        for (variant, module, count, affine) in [
            (Variant::Shadow, &modules[0], 5, false),
            (Variant::Opaque, &modules[1], 8, false),
            (Variant::Painted, &modules[1], 9, false),
            (Variant::Shadow, &modules[0], 4, true),
            (Variant::Opaque, &modules[1], 7, true),
            (Variant::Painted, &modules[1], 8, true),
        ] {
            let vs = module
                .entry_points
                .iter()
                .find(|main| main.name == variant.entry(affine))
                .unwrap();
            let mut bindings = Vec::new();
            let mut add = |binding: &Option<Binding>| {
                let Some(Binding::Location { location, .. }) = binding else {
                    panic!("unexpected built-in")
                };
                bindings.push(*location);
            };
            for arg in &vs.function.arguments {
                if let TypeInner::Struct { members, .. } = &module.types[arg.ty].inner {
                    for field in members {
                        add(&field.binding);
                    }
                } else {
                    add(&arg.binding);
                }
            }
            assert_eq!(bindings.len(), count);
            let mut declared = Vec::new();
            for (layout, full) in variant.layouts(affine).iter().zip([&vertex, &instance]) {
                assert_eq!(layout.array_stride, full.array_stride);
                assert_eq!(layout.step_mode, full.step_mode);
                for attr in layout.attributes {
                    assert!(full.attributes.contains(attr));
                    declared.push(attr.shader_location);
                }
            }
            declared.sort_unstable();
            bindings.sort_unstable();
            assert_eq!(bindings, declared);
        }
    }

    #[test]
    fn affine_preserves_translation_paint_and_rejects_mixed_rows_atomically() {
        let mut row = StreamInstance {
            transform: InstanceData::from_cols_array_2d([
                [0., 2., 3., 0.],
                [1., 0., 3., 0.],
                [4., 5., 6., 0.],
                [-11., 0.75, 9., 1.],
            ]),
            blend: [0.625; 12],
        };
        for w in [-0.0, 0.01, f32::NAN] {
            let mut mixed = [row; 2];
            mixed[1].transform.model_col2[3] = w;
            let original = mixed;
            assert!(!pack_affine(&mut mixed));
            assert_eq!(bytemuck::bytes_of(&mixed), bytemuck::bytes_of(&original));
        }
        let mut projective = row;
        projective.transform.model_col3[3] = 0.99;
        assert!(!pack_affine(&mut [projective]));
        let original = row;
        assert!(pack_affine(std::slice::from_mut(&mut row)));
        let m = row.transform;
        assert_eq!(
            [m.model_col0[3], m.model_col1[3], m.model_col2[3], 1.],
            original.transform.model_col3
        );
        assert_eq!(m.model_col3, original.transform.model_col3);
        assert_eq!(row.blend, original.blend);
        let list = [InstancedBatch {
            material_id: MaterialId(0),
            ..batch(0)
        }];
        let mut mats = [PbrMaterial::default()];
        assert!(all_opaque(&list, &mats));
        assert!(!all_opaque(&list, &[]));
        mats[0].double_sided = true;
        assert!(!all_opaque(&list, &mats));
        mats[0].double_sided = false;
        mats[0].alpha_mode = AlphaMode::Mask { cutoff: 0.5 };
        assert!(!all_opaque(&list, &mats));
        mats[0].alpha_mode = AlphaMode::Blend;
        assert!(!all_opaque(&list, &mats));
    }

    #[test]
    fn projection_row_is_exact_for_every_atlas_tile() {
        use bytemuck::Zeroable;
        let mut camera = CameraUniform::zeroed();
        camera.cascade_vp.fill(Mat4::IDENTITY.to_cols_array_2d());
        assert!(orthographic_rows(&camera));
        for tile in 0..camera.cascade_vp.len() {
            let mut changed = camera;
            changed.cascade_vp[tile][2][3] = -0.0;
            assert!(!orthographic_rows(&changed));
            changed.cascade_vp[tile][2][3] = -1.;
            assert!(!orthographic_rows(&changed));
            changed.cascade_vp[tile][2][3] = 0.;
            changed.cascade_vp[tile][3][3] = 0.;
            assert!(!orthographic_rows(&changed));
        }
        camera.spot_shadow_info[0] = 1.;
        assert!(!orthographic_rows(&camera));
    }
}
