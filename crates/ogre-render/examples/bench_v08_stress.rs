use ogre_assets::{
    AnimationChannel, AnimationClip, AnimationPlayer, Joint, Keyframe, MeshData, MorphTarget,
    ParticleSystem, ParticleSystemDef, PbrMaterial, Skeleton, TextureData,
};
use ogre_core::{EulerRot, Light, LodLevel, MaterialId, MeshId, Quat, SceneManager, Vec3};
use ogre_render::{render_offscreen_rgba_multi_skin, CompositorConfig, RenderConfig, RenderQueue};
use std::time::Instant;

fn bench_dod_lod_50k() {
    let mut sm = SceneManager::new("Stress50kLod");
    sm.create_camera("Cam", 16.0 / 9.0);
    let root = sm.root_scene_node();
    let count = 50_000usize;
    let side = (count as f32).sqrt().ceil() as usize;
    let mut nodes = Vec::with_capacity(count);

    for i in 0..count {
        let x = (i % side) as f32 * 1.1 - (side as f32 * 0.55);
        let z = (i / side) as f32 * 1.1 - (side as f32 * 0.55);
        let node = sm.create_scene_node(root, format!("N_{i}")).unwrap();
        let _ = sm.nodes_mut().set_position(node, Vec3::new(x, 0.0, z));
        let ent = sm.create_entity(format!("E_{i}"), MeshId(0), MaterialId((i as u32) % 8));
        let _ = sm.set_entity_lods(
            ent,
            vec![
                LodLevel {
                    max_distance: 25.0,
                    mesh_id: MeshId(0),
                },
                LodLevel {
                    max_distance: 80.0,
                    mesh_id: MeshId(1),
                },
                LodLevel {
                    max_distance: f32::INFINITY,
                    mesh_id: MeshId(2),
                },
            ],
        );
        let _ = sm.attach_entity_to_node(ent, node);
        nodes.push(node);
    }

    let mut queue = RenderQueue::new();
    sm.update_scene_graph();
    queue.extract_visible_from_scene(&mut sm);

    let frames = 12usize;
    let mut total_transform_us = 0.0f64;
    let mut total_cull_lod_batch_us = 0.0f64;

    for f in 0..frames {
        let rot = Quat::from_euler(EulerRot::YXZ, (f as f32) * 0.02, 0.1, 0.0);
        for &n in &nodes {
            let _ = sm.nodes_mut().set_rotation(n, rot);
        }
        let t0 = Instant::now();
        sm.update_scene_graph();
        let t1 = Instant::now();
        queue.extract_visible_from_scene(&mut sm);
        let t2 = Instant::now();
        total_transform_us += t1.duration_since(t0).as_secs_f64() * 1e6;
        total_cull_lod_batch_us += t2.duration_since(t1).as_secs_f64() * 1e6;
    }

    let t_ms = (total_transform_us / frames as f64) / 1000.0;
    let c_ms = (total_cull_lod_batch_us / frames as f64) / 1000.0;
    let stats = sm.last_culling_stats();
    println!(
        "[1] DOD 50k + 3-tier LOD: transform={t_ms:.3} ms | cull+lod+batch={c_ms:.3} ms | total={:.3} ms | visible={} | culled={} | batches={}",
        t_ms + c_ms,
        stats.visible_entities,
        stats.culled_entities,
        queue.batches().len()
    );
}

fn build_16_joint_rig() -> (Skeleton, Vec<AnimationClip>) {
    let mut joints = Vec::with_capacity(16);
    for i in 0..16usize {
        joints.push(Joint {
            name: format!("Bone_{i}"),
            parent: if i == 0 { None } else { Some(i - 1) },
            inverse_bind_matrix: ogre_core::Mat4::from_translation(Vec3::new(
                0.0,
                -(i as f32) * 0.2,
                0.0,
            )),
            rest_translation: Vec3::new(0.0, if i == 0 { 0.0 } else { 0.2 }, 0.0),
            rest_rotation: Quat::IDENTITY,
            rest_scale: Vec3::ONE,
        });
    }
    let channels: Vec<AnimationChannel> = (0..16)
        .map(|i| AnimationChannel {
            joint_index: i,
            translations: vec![Keyframe {
                time_sec: 0.0,
                value: Vec3::new(0.0, if i == 0 { 0.0 } else { 0.2 }, 0.0),
            }],
            rotations: vec![
                Keyframe {
                    time_sec: 0.0,
                    value: Quat::from_rotation_z(-0.15),
                },
                Keyframe {
                    time_sec: 0.5,
                    value: Quat::from_rotation_z(0.15),
                },
                Keyframe {
                    time_sec: 1.0,
                    value: Quat::from_rotation_z(-0.15),
                },
            ],
            scales: vec![Keyframe {
                time_sec: 0.0,
                value: Vec3::ONE,
            }],
            ..AnimationChannel::default()
        })
        .collect();
    let clip = AnimationClip {
        name: "StressWave16".to_string(),
        duration_sec: 1.0,
        channels,
    };
    (
        Skeleton {
            name: "StressRig16".to_string(),
            joints,
        },
        vec![clip],
    )
}

fn bench_multi_skeleton_16x16() {
    let (base_skel, base_clips) = build_16_joint_rig();
    let mut rigs: Vec<(Skeleton, Vec<AnimationClip>, AnimationPlayer)> = (0..16)
        .map(|i| {
            let mut p = AnimationPlayer::default();
            p.play(0, true);
            p.advance((i as f32) * 0.05, &base_clips);
            (base_skel.clone(), base_clips.clone(), p)
        })
        .collect();

    let frames = 200usize;
    let t0 = Instant::now();
    let mut checksum = 0.0f32;
    for _ in 0..frames {
        for (skel, clips, player) in &mut rigs {
            player.advance(0.016, clips);
            let mats = player.evaluate_skin_matrices(skel, clips);
            checksum += mats[15].w_axis.y;
        }
    }
    let avg_ms = (t0.elapsed().as_secs_f64() * 1000.0) / frames as f64;
    println!(
        "[2] Multi-Skeleton (16 chars x 16 joints = 256 bones): avg={avg_ms:.3} ms/frame (checksum={checksum:.2})"
    );
}

fn bench_dod_particles_10k() {
    let def = ParticleSystemDef {
        name: "Stress10k".to_string(),
        quota: 10_000,
        particle_size: 0.08,
        emission_rate: 100_000.0,
        time_to_live: 4.0,
        velocity: 3.5,
        direction: Vec3::Y,
        spread_angle_rad: 0.7,
        force_vector: Vec3::new(0.0, -3.2, 0.0),
        color: [1.0, 0.7, 0.2, 1.0],
    };
    let mut ps = ParticleSystem::new(def, Vec3::ZERO);
    // Warm up to full 10,000 quota.
    for _ in 0..10 {
        ps.step(0.02);
    }
    assert_eq!(ps.active_count(), 10_000);

    let frames = 100usize;
    let mut total_step_us = 0.0f64;
    let mut total_pack_us = 0.0f64;
    let mut total_mats = 0usize;
    for _ in 0..frames {
        let t0 = Instant::now();
        ps.step(0.016);
        let t1 = Instant::now();
        let mats = ps.collect_instance_matrices();
        let t2 = Instant::now();
        total_mats += mats.len();
        total_step_us += t1.duration_since(t0).as_secs_f64() * 1e6;
        total_pack_us += t2.duration_since(t1).as_secs_f64() * 1e6;
    }
    let step_ms = (total_step_us / frames as f64) / 1000.0;
    let pack_ms = (total_pack_us / frames as f64) / 1000.0;
    println!(
        "[3] DOD Particles (10,000 active): integrate={step_ms:.3} ms | pack_matrices={pack_ms:.3} ms | total={:.3} ms (samples={total_mats})",
        step_ms + pack_ms
    );
}

fn bench_raycast_1000() {
    let mut sm = SceneManager::new("Raycast1k");
    sm.create_camera("Cam", 16.0 / 9.0);
    let root = sm.root_scene_node();
    for i in 0..1_000usize {
        let x = ((i % 25) as f32 - 12.0) * 1.4;
        let z = ((i / 25) as f32 - 20.0) * 1.4;
        let n = sm.create_scene_node(root, format!("R_{i}")).unwrap();
        let _ = sm.nodes_mut().set_position(n, Vec3::new(x, 0.0, z));
        let e = sm.create_entity(format!("RE_{i}"), MeshId(0), MaterialId(0));
        let _ = sm.attach_entity_to_node(e, n);
    }
    sm.update_scene_graph();

    let queries = 500usize;
    let mut hits = 0usize;
    let t0 = Instant::now();
    for q in 0..queries {
        let u = 0.2 + ((q % 20) as f32) * 0.03;
        let v = 0.2 + (((q / 20) % 20) as f32) * 0.03;
        if sm.pick_entity_at_screen(u, v).is_some() {
            hits += 1;
        }
    }
    let avg_us = (t0.elapsed().as_secs_f64() * 1e6) / queries as f64;
    println!(
        "[4] 3D Raycast Picking (1,000 entities): avg={avg_us:.2} us/query (hits={hits}/{queries})"
    );
}

fn bench_gpu_offscreen_v08() {
    let mut sm = SceneManager::new("GpuStressV08");
    let _ = sm.create_camera("Cam", 640.0 / 360.0);
    if let Some(cam) = sm.active_camera_mut() {
        cam.position = Vec3::new(0.0, 2.2, 6.5);
        cam.target = Vec3::new(0.0, 0.5, 0.0);
    }
    sm.create_light(Light::directional(
        "Sun",
        Vec3::new(-0.5, -1.0, -0.4),
        Vec3::new(1.0, 0.96, 0.9),
        2.5,
    ));
    let root = sm.root_scene_node();

    // Non-shadow-casting floor
    let floor_n = sm.create_scene_node(root, "Floor").unwrap();
    let _ = sm
        .nodes_mut()
        .set_position(floor_n, Vec3::new(0.0, -0.2, 0.0));
    let _ = sm
        .nodes_mut()
        .set_scale(floor_n, Vec3::new(14.0, 0.2, 14.0));
    let floor_e = sm.create_entity("FloorEnt", MeshId(0), MaterialId(0));
    let _ = sm.set_entity_cast_shadows(floor_e, false);
    let _ = sm.attach_entity_to_node(floor_e, floor_n);

    // 4 independent skinned characters (slots 1..=4)
    let (skel, clips) = Skeleton::procedural_wave_rig();
    let mut palettes = Vec::new();
    for i in 0..4u32 {
        let mut player = AnimationPlayer::default();
        player.play((i as usize) % 2, true);
        player.advance(0.18 + (i as f32) * 0.25, &clips);
        palettes.push(player.evaluate_skin_matrices(&skel, &clips));

        let n = sm
            .create_scene_node(root, format!("SkinnedChar_{i}"))
            .unwrap();
        let x = -2.4 + (i as f32) * 1.6;
        let _ = sm.nodes_mut().set_position(n, Vec3::new(x, 0.0, 0.0));
        let e = sm.create_entity(format!("SkinnedEnt_{i}"), MeshId(1), MaterialId(1));
        let _ = sm.set_entity_skin(e, Some(i + 1));
        let _ = sm.attach_entity_to_node(e, n);
    }

    // Morphed Clearcoat Double-Sided hero prop
    let mut base_cube = MeshData::unit_cube("MorphedClearcoatCube");
    let deltas = vec![[0.0, 0.35, 0.0]; base_cube.vertices.len()];
    let normal_deltas = vec![[0.0, 0.0, 0.0]; base_cube.vertices.len()];
    base_cube.morph_targets.push(MorphTarget {
        name: "StretchY".to_string(),
        position_deltas: deltas,
        normal_deltas,
    });
    let morphed_cube = base_cube.evaluate_morphed(&[0.65]);

    let hero_n = sm.create_scene_node(root, "MorphedHero").unwrap();
    let _ = sm
        .nodes_mut()
        .set_position(hero_n, Vec3::new(0.0, 0.9, 2.0));
    let hero_e = sm.create_entity("HeroEnt", MeshId(2), MaterialId(2));
    let _ = sm.attach_entity_to_node(hero_e, hero_n);

    let meshes = vec![
        MeshData::unit_cube("UnitCube"),
        MeshData::skinned_beam("SkinnedBeam", 10),
        morphed_cube,
    ];
    let materials = vec![
        PbrMaterial {
            name: "SlateFloor".to_string(),
            base_color: [0.22, 0.26, 0.34, 1.0],
            metallic: 0.05,
            roughness: 0.72,
            ..PbrMaterial::default()
        },
        PbrMaterial {
            name: "TealClearcoat".to_string(),
            base_color: [0.16, 0.84, 0.72, 1.0],
            metallic: 0.35,
            roughness: 0.26,
            clearcoat: 0.85,
            clearcoat_roughness: 0.1,
            ..PbrMaterial::default()
        },
        PbrMaterial {
            name: "CrimsonDoubleSidedClearcoat".to_string(),
            base_color: [0.92, 0.18, 0.22, 1.0],
            metallic: 0.45,
            roughness: 0.2,
            clearcoat: 1.0,
            clearcoat_roughness: 0.06,
            double_sided: true,
            ..PbrMaterial::default()
        },
    ];
    let textures = vec![TextureData::procedural_panel_normal("Normal", 64)];
    let config = RenderConfig {
        width: 640,
        height: 360,
        ..RenderConfig::default()
    };

    let t0 = Instant::now();
    let frame = pollster::block_on(render_offscreen_rgba_multi_skin(
        &config,
        &mut sm,
        &meshes,
        &materials,
        &textures,
        CompositorConfig::default(),
        &palettes,
    ))
    .expect("offscreen Metal GPU stress render should succeed");
    let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
    println!(
        "[5] Real Metal GPU Offscreen (640x360, 3-CSM + 4x Multi-Skin + Clearcoat + Double-Sided + Morph + Readback): total_init_and_frame={elapsed_ms:.2} ms | mean_luma={:.2}",
        frame.mean_luma()
    );
}

fn main() {
    println!("=== OgreWM v0.8.0 Comprehensive Stress Benchmark (Release) ===");
    bench_dod_lod_50k();
    bench_multi_skeleton_16x16();
    bench_dod_particles_10k();
    bench_raycast_1000();
    bench_gpu_offscreen_v08();
}
