//! Device upload, shadow selection and headless rendering properties.
use crate::*;
use ogre_core::{
    EntityHandle, Light, LightType, Mat4, MaterialId, MeshId, RenderableInstance, SceneManager,
    Vec3,
};
use proptest::prelude::*;

pub(crate) fn config() -> ProptestConfig {
    ProptestConfig {
        cases: 48,
        failure_persistence: None,
        ..ProptestConfig::default()
    }
}

fn light(kind: u8, key: usize) -> Light {
    let mut light = Light::directional("source", Vec3::NEG_Y, Vec3::ONE, key as f32 + 1.);
    light.light_type = match kind {
        0 => LightType::Directional,
        1 => LightType::Point { range: 10. },
        _ => LightType::Spot {
            range: 10.,
            inner_angle_rad: 0.3,
            outer_angle_rad: 0.5,
        },
    };
    light
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn directional_and_spot_shadow_slots_follow_order_after_truncation(
        kinds in prop::collection::vec(0u8..3, 0..14), shadows in any::<bool>()
    ) {
        let mut scene = SceneManager::new("lights");
        let config = CompositorConfig { shadows_enabled: shadows, ..Default::default() };
        prop_assert!(scene.set_lights_packed(&[]));
        for (i, &kind) in kinds.iter().enumerate() {
            scene.create_light(light(kind, i));
        }
        let gpu = LightArrayUniform::from_scene_manager(&scene, &config);
        let mut slots: Vec<_> = (0..kinds.len()).collect();
        if let Some(primary) = kinds.iter().position(|&k| k == 0) {
            slots[..=primary].rotate_right(1);
        }
        slots.truncate(MAX_LIGHTS);
        prop_assert_eq!(gpu.ambient_count[3], slots.len() as f32);
        prop_assert_eq!(gpu.shadow_params[0] > 0., shadows && !slots.is_empty());
        for (slot, &i) in slots.iter().enumerate() {
            prop_assert_eq!(gpu.lights[slot].pos_type[3], f32::from(kinds[i]));
            prop_assert_eq!(gpu.lights[slot].color_intensity[3], i as f32 + 1.);
        }
        let expected = slots.iter().position(|&i| kinds[i] == 2);
        let spot = uniforms::primary_spot_light_slot(scene.lights());
        prop_assert_eq!(spot.map(|s| s.0), expected);
        if let Some((slot, source)) = spot {
            prop_assert_eq!(source.intensity, gpu.lights[slot].color_intensity[3]);
            prop_assert!(uniforms::compute_spot_light_vp(source).is_finite());
        }
    }

    #[test]
    fn wide_spotlight_keeps_ordered_finite_cone_edges(
        angle in 1.54f32..1.569, gap in 0.0001f32..0.001
    ) {
        let mut spot = light(2, 0);
        spot.light_type = LightType::Spot {
            range: 12., inner_angle_rad: angle, outer_angle_rad: angle + gap,
        };
        let gpu = LightArrayUniform::from_scene(&[spot], Vec3::ZERO, &Default::default());
        let [inner, outer, _, _] = gpu.lights[0].spot_params;
        prop_assert!(0. < outer && outer < inner && inner <= 1.);
    }

    #[test]
    fn nonfinite_spotlight_parameters_keep_lighting_and_shadow_projection_finite(
        range in 0.1f32..1000., angle in 0.01f32..1.5, gap in 0.01f32..0.5,
    ) {
        for bad in [f32::NAN, f32::NEG_INFINITY, f32::INFINITY] {
            for (range, inner_angle_rad, outer_angle_rad) in [
                (bad, angle, angle + gap),
                (range, bad, angle + gap),
                (range, angle, bad),
                (bad, bad, bad),
            ] {
                let mut spot = light(2, 0);
                spot.light_type = LightType::Spot { range, inner_angle_rad, outer_angle_rad };
                let gpu = LightArrayUniform::from_scene(std::slice::from_ref(&spot), Vec3::ZERO, &Default::default());
                let [inner, outer, _, _] = gpu.lights[0].spot_params;
                let distance = gpu.lights[0].dir_range[3];
                prop_assert!(distance.is_finite() && distance >= 0.1);
                prop_assert!(0. < outer && outer < inner && inner <= 1.);
                prop_assert!(uniforms::compute_spot_light_vp(&spot).is_finite());
            }
        }
    }

    #[test]
    fn hdr_raw_and_rle_match_at_exact_decoded_budget_and_reject_truncation(
        width in 8u8..=127, values in prop::collection::vec(4u8..=250, 2..24), flip in any::<bool>(),
        cut in 1usize..32,
    ) {
        let height = values.len();
        let sign = if flip { '+' } else { '-' };
        let mut raw = format!("#?RADIANCE\n\n{sign}Y {height} +X {width}\n").into_bytes();
        let mut rle = raw.clone();
        for &value in &values {
            let pixel = [value, 5, 8, 136];
            for _ in 0..width {
                raw.extend(pixel);
            }
            rle.extend([2, 2, 0, width]);
            for channel in pixel {
                rle.extend([128 + width, channel]);
            }
        }
        let budget = usize::from(width) * height * size_of::<[f32; 3]>();
        for bytes in [raw, rle] {
            prop_assert!(parse_radiance_hdr_with_budget(&bytes, budget - 1).is_err());
            prop_assert!(parse_radiance_hdr_with_budget(&bytes[..bytes.len() - cut], budget).is_err());
            let decoded = parse_radiance_hdr_with_budget(&bytes, budget).unwrap();
            prop_assert_eq!(decoded.pixels.len(), height * usize::from(width));
            for (y, row) in decoded.pixels.chunks_exact(width.into()).enumerate() {
                let value = values[if flip { height - y - 1 } else { y }];
                prop_assert!(row.iter().all(|p| *p == [f32::from(value) + 0.5, 5.5, 8.5]));
            }
        }
    }

    #[test]
    fn hdr_rejects_axis_swaps_and_corrupt_scanline_runs(
        width in 8u8..=120, axis in prop::sample::select(vec!["-X", "+X", "Y", "-Z"]),
        over in 1u8..=7,
    ) {
        let mut header = format!("#?RGBE\n\n{axis} 1 +X {width}\n").into_bytes();
        header.extend([2, 2, 0, width]);
        for _ in 0..4 { header.extend([width + 128, 42]); }
        prop_assert!(parse_radiance_hdr(&header).is_err());
        let mut valid = format!("#?RGBE\n\n-Y 1 +X {width}\n").into_bytes();
        valid.extend([2, 2, 0, width]);
        valid.extend([width + 128 + over, 42]);
        valid.extend([width + 128, 42].repeat(3));
        prop_assert!(parse_radiance_hdr(&valid).is_err());
    }

    #[test]
    fn tangent_encoding_keeps_the_shader_direction_and_handedness(
        xyz in prop::array::uniform3(-1f32..1.), negative in any::<bool>()
    ) {
        let direction = Vec3::from_array(xyz).normalize_or_zero();
        prop_assume!(direction.length_squared() > 0.99);
        let packed = pipeline::pack_tangent_f32(direction.extend(if negative { -1. } else { 1. }).to_array());
        prop_assert!(packed.is_normal());
        let bits = packed.to_bits();
        prop_assert_eq!((bits & (1 << 26)) == 0, negative);
        let axis = |word: u32| (word & 8191) as f32 * (2. / 8191.) - 1.;
        let x = axis(bits);
        let y = axis(bits >> 13);
        let z = 1. - x.abs() - y.abs();
        let t = (-z).max(0.);
        let decoded = Vec3::new(x - t.copysign(x), y - t.copysign(y), z).normalize();
        prop_assert!(decoded.distance(direction) < 0.0006);
    }

    #[test]
    fn sorted_batches_preserve_skin_shadow_and_transform_associations(
        keys in prop::collection::vec((0u32..3, 0u32..3, 0u32..5, any::<bool>()), 1..100),
        edit in any::<usize>()
    ) {
        let mut rows: Vec<_> = keys.iter().enumerate().map(|(i,&(mesh, material, skin, cast))| {
            RenderableInstance {
                entity: EntityHandle::new(i as u32, 0),
                mesh_id: MeshId(mesh), material_id: MaterialId(material),
                world_matrix: Mat4::from_translation(Vec3::X * i as f32),
                skin_index: skin, cast_shadows: cast,
            }
        }).collect();
        let mut queue = RenderQueue::new();
        queue.build_batches(&mut rows);
        let edit = edit % rows.len();
        queue.update_instance_world(edit, Mat4::from_translation(Vec3::Y));
        let mut offset = 0;
        let mut seen = vec![false; rows.len()];
        for batch in queue.batches() {
            prop_assert_eq!(batch.first_instance as usize, offset);
            for _ in 0..batch.instance_count {
                let index = rows[offset].entity.index() as usize;
                prop_assert!(!seen[index]);
                seen[index] = true;
                prop_assert_eq!(keys[index], (batch.mesh_id.0, batch.material_id.0, batch.skin_index, batch.cast_shadows));
                let p = if offset == edit { Vec3::Y } else { Vec3::X * index as f32 };
                prop_assert_eq!(queue.instances()[offset].model_col3, p.extend(1.).to_array());
                offset += 1;
            }
        }
        prop_assert!(seen.into_iter().all(|yes| yes));
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod gpu {
    use super::*;
    use ogre_assets::{MeshData, PbrMaterial, TextureData, TextureFormat};
    use proptest::test_runner::TestRunner;

    fn context() -> Option<WgpuContext> {
        match pollster::block_on(WgpuContext::initialize(&RenderConfig::default(), None)) {
            Ok(ctx) => Some(ctx),
            Err(error) if std::env::var_os("OGRE_REQUIRE_GPU_TESTS").is_some() => {
                panic!("Required headless GPU initialization failed: {error}");
            }
            Err(_) => None,
        }
    }

    #[test]
    fn bad_texture_payloads_fall_back_before_device_validation() {
        let Some(ctx) = context() else { return };
        let limit = ctx.device.limits().max_texture_dimension_2d;
        let inputs = (limit + 1..=u32::MAX, 0usize..16, 0u32..5);
        TestRunner::new(config())
            .run(&inputs, |(oversized, bytes, compression)| {
                let mut data = TextureData::solid_rgba("invalid", [0; 4], true);
                data.bytes.resize(bytes, 0);
                ctx.device.push_error_scope(wgpu::ErrorFilter::Validation);
                for (width, format) in [
                    (oversized, TextureFormat::Rgba8Unorm),
                    (2, TextureFormat::Rgba8UnormSrgb),
                    (
                        4,
                        TextureFormat::Ktx2Compressed {
                            vk_format: 145,
                            supercompression: compression,
                        },
                    ),
                ] {
                    data.width = width;
                    data.height = 4;
                    data.format = format;
                    let tex = GpuTexture::from_texture_data(&ctx.device, &ctx.queue, &data);
                    prop_assert_eq!((tex._texture.width(), tex._texture.height()), (1, 1));
                }
                ctx.queue.submit([]);
                let err = pollster::block_on(ctx.device.pop_error_scope());
                prop_assert!(err.is_none(), "unexpected validation error: {:?}", err);
                Ok(())
            })
            .unwrap();
    }

    // Equivalent scenes take distinct draw paths. Independent material IDs
    // force one reference draw per cube. Sharing one ID enables instancing.
    fn render(grouped: bool, scale: f32, coat: f32, roughness: f32, msaa: u32) -> OffscreenFrame {
        let mut scene = SceneManager::new("units");
        scene.create_camera("main", 1.);
        scene.active_camera_mut().unwrap().position = Vec3::Z * 4.;
        scene.create_light(Light::directional("key", Vec3::NEG_Z, Vec3::ONE, 1.));
        // With an odd render extent the central pixel has exactly opposite view and fill.
        scene.create_light(Light::directional("fill", Vec3::Z, Vec3::ONE, 0.6));
        let mut mesh = MeshData::unit_cube("cube");
        for vertex in &mut mesh.vertices {
            for component in &mut vertex.position {
                *component /= scale;
            }
        }
        for i in 0..3 {
            let node = scene
                .create_scene_node(scene.root_scene_node(), "node")
                .unwrap();
            scene
                .nodes_mut()
                .set_position(node, Vec3::X * (i as f32 - 1.))
                .unwrap();
            scene
                .nodes_mut()
                .set_scale(node, Vec3::splat(0.75 * scale))
                .unwrap();
            let handle =
                scene.create_entity("cube", MeshId(0), MaterialId(if grouped { 0 } else { i }));
            scene.attach_entity_to_node(handle, node).unwrap();
        }
        scene.update_scene_graph();
        let mut queue = RenderQueue::new();
        queue.extract_visible_from_scene(&mut scene);
        assert_eq!(queue.batches().len(), if grouped { 1 } else { 3 });
        let material = PbrMaterial {
            base_color: [0.01, 0.82, 0.02, 1.],
            clearcoat: coat,
            roughness,
            ..Default::default()
        };
        let cfg = RenderConfig {
            width: 65,
            height: 65,
            ..Default::default()
        };
        let post = CompositorConfig {
            msaa_samples: msaa,
            ibl_intensity: 0.,
            bloom_intensity: 0.,
            ..Default::default()
        };
        pollster::block_on(render_offscreen_rgba(
            &cfg,
            &mut scene,
            &[mesh],
            &vec![material; 3],
            &[],
            post,
        ))
        .expect("headless GPU render failed after successful initialization")
    }

    #[test]
    fn instancing_and_model_units_preserve_lit_pixels_and_ssim() {
        if context().is_none() {
            return;
        }
        // Every generated pair crosses the small-model normal-matrix threshold.
        let strategy = (7i32..=8, 0f32..0.6, 0.4f32..0.9);
        TestRunner::new(ProptestConfig {
            cases: 3,
            max_shrink_iters: 0,
            ..config()
        })
        .run(&strategy, |(exponent, coat, roughness)| {
            for samples in [1, 4] {
                let reference = render(false, 1., coat, roughness, samples);
                let grouped = render(true, 2f32.powi(-exponent), coat, roughness, samples);
                let score = grouped.ssim_rgb(&reference);
                prop_assert!(score.is_finite() && score >= 0.999, "SSIM {}", score);
                for x in [13, 32, 51] {
                    let [r, g, b, _] = grouped.pixel(x, 32);
                    prop_assert!(
                        g > r.max(b).saturating_add(20),
                        "unlit pixel {:?}",
                        [r, g, b]
                    );
                }
            }
            Ok(())
        })
        .unwrap();
    }
}
