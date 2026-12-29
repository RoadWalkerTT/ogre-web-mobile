//! Generate small, structurally valid assets and perturb one contract at a time.
use super::*;
use glam::{Mat4, Quat, Vec3};
use proptest::prelude::*;
use std::collections::HashSet;

fn glb(json: &str, bin: &[u8]) -> Vec<u8> {
    gltf::binary::Glb {
        header: gltf::binary::Header {
            magic: *b"glTF",
            version: 2,
            length: 0,
        },
        json: json.as_bytes().into(),
        bin: Some(bin.into()),
    }
    .to_vec()
    .unwrap()
}

fn budgeted(bytes: &[u8]) -> LoadedSceneAsset {
    let asset = load_gltf_from_slice(bytes).unwrap();
    let n = asset.estimated_decoded_bytes;
    assert!(n > 0);
    assert!(load_gltf_from_slice_with_budget(bytes, n - 1).is_err());
    let exact = load_gltf_from_slice_with_budget(bytes, n).unwrap();
    assert_eq!(exact.estimated_decoded_bytes, n);
    asset
}

fn tree(parents: &[usize], extra_child: Option<usize>) -> String {
    // Reverse storage order so every child precedes its parent in the input.
    let n = parents.len();
    let mut children = vec![Vec::new(); n + 1];
    for (i, &parent) in parents.iter().enumerate() {
        children[parent].push(n - i - 1);
    }
    if let Some(source) = extra_child {
        children[n].push(n - source);
    }
    let nodes = children
        .iter()
        .enumerate()
        .rev()
        .map(|(i, list)| {
            if list.is_empty() {
                format!(r#"{{"name":"n{i}"}}"#)
            } else {
                format!(r#"{{"name":"n{i}","children":{list:?}}}"#)
            }
        })
        .collect::<Vec<_>>()
        .join(",");
    format!(
        r#"{{"asset":{{"version":"2.0"}}, "scene":1,
        "scenes":[{{"nodes":[{}]}},{{"nodes":[{n}]}}],
        "nodes":[{nodes},{{"name":"unused"}}]}}"#,
        n + 1
    )
}

fn primitive(indices: &[u8], mode: u8) -> Vec<u8> {
    let mut bin = vec![0; 12 * 16];
    bin.extend_from_slice(indices);
    let doc = format!(
        r#"{{
        "asset":{{"version":"2.0"}},"nodes":[{{"mesh":0}}],
        "materials":[{{"name":"explicit"}}],
        "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}},"indices":1,"mode":{mode}}}]}}],
        "buffers":[{{"byteLength":{}}}],
        "bufferViews":[{{"buffer":0,"byteLength":192}},{{"buffer":0,"byteOffset":192,"byteLength":{}}}],
        "accessors":[{{"bufferView":0,"count":16,"componentType":5126,"type":"VEC3","min":[0,0,0],"max":[0,0,0]}},
                     {{"bufferView":1,"count":{},"componentType":5121,"type":"SCALAR"}}]
    }}"#,
        bin.len(),
        indices.len(),
        indices.len()
    );
    glb(&doc, &bin)
}

fn skinned_triangle(count: u16, joints: [[u16; 4]; 3], weights: [[f32; 4]; 3]) -> Vec<u8> {
    let nodes = vec!["{}"; usize::from(count)].join(",");
    let ids = (0..count).collect::<Vec<_>>();
    let doc = format!(
        r#"{{
        "asset":{{"version":"2.0"}},
        "nodes":[{nodes},{{"mesh":0,"skin":0}}],"skins":[{{"joints":{ids:?}}}],
        "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0,"JOINTS_0":1,"WEIGHTS_0":2}}}}]}}],
        "buffers":[{{"byteLength":108}}],
        "bufferViews":[{{"buffer":0,"byteLength":36}},{{"buffer":0,"byteOffset":36,"byteLength":24}},
                       {{"buffer":0,"byteOffset":60,"byteLength":48}}],
        "accessors":[{{"bufferView":0,"count":3,"componentType":5126,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}},
                     {{"bufferView":1,"count":3,"componentType":5123,"type":"VEC4"}},
                     {{"bufferView":2,"count":3,"componentType":5126,"type":"VEC4"}}]
    }}"#
    );
    let positions = [0f32, 0., 0., 1., 0., 0., 0., 1., 0.];
    let mut bin = positions
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect::<Vec<_>>();
    bin.extend(joints.into_iter().flatten().flat_map(u16::to_le_bytes));
    bin.extend(weights.into_iter().flatten().flat_map(f32::to_le_bytes));
    glb(&doc, &bin)
}

fn animations(count: usize, targets: &[(usize, bool)], cubic: bool) -> Vec<u8> {
    let nodes = vec!["{}"; count + 1].join(",");
    let skins = (0..count)
        .map(|i| format!(r#"{{"joints":[{i}]}}"#))
        .collect::<Vec<_>>()
        .join(",");
    let clips = targets
        .iter()
        .enumerate()
        .map(|(i, &(target, step))| {
            let mode = if cubic {
                "CUBICSPLINE"
            } else if step {
                "STEP"
            } else {
                "LINEAR"
            };
            format!(
                r#"{{"name":"clip{i}",
            "channels":[{{"sampler":0,"target":{{"node":{target},"path":"translation"}}}}],
            "samplers":[{{"input":0,"output":1,"interpolation":"{mode}"}}]}}"#
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    let mut keys = vec![0f32, 1., 2.];
    for x in [0., 4., 8.] {
        // Cubic keys have an incoming tangent, value and outgoing tangent.
        if cubic {
            keys.extend([0.; 3]);
        }
        keys.extend([x, 0., 0.]);
        if cubic {
            keys.extend([0.; 3]);
        }
    }
    let bytes = keys
        .into_iter()
        .flat_map(f32::to_le_bytes)
        .collect::<Vec<_>>();
    let doc = format!(
        r#"{{
        "asset":{{"version":"2.0"}},"nodes":[{nodes}],"skins":[{skins}],"animations":[{clips}],
        "buffers":[{{"byteLength":{}}}],
        "bufferViews":[{{"buffer":0,"byteLength":12}},{{"buffer":0,"byteOffset":12,"byteLength":{}}}],
        "accessors":[{{"bufferView":0,"count":3,"componentType":5126,"type":"SCALAR","min":[0],"max":[2]}},
                     {{"bufferView":1,"count":{},"componentType":5126,"type":"VEC3"}}]
    }}"#,
        bytes.len(),
        bytes.len() - 12,
        (bytes.len() - 12) / 12
    );
    glb(&doc, &bytes)
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn scene_selection_preserves_ancestry_and_charges_each_node(
        choices in prop::collection::vec(any::<usize>(), 2..90),
    ) {
        let parents = choices.iter().enumerate().map(|(i, n)| n % (i+1)).collect::<Vec<_>>();
        let doc = tree(&parents, None);
        let loaded = budgeted(doc.as_bytes());
        prop_assert_eq!(loaded.nodes.len(), parents.len()+1);
        let mut seen = HashSet::new();
        for (index, node) in loaded.nodes.iter().enumerate() {
            let id: usize = node.name[1..].parse().unwrap();
            prop_assert!(seen.insert(id));
            if id == 0 {
                prop_assert_eq!((index, node.parent), (0,None));
            } else {
                let parent = node.parent.unwrap();
                prop_assert!(parent < index);
                prop_assert_eq!(&loaded.nodes[parent].name, &format!("n{}", parents[id-1]));
            }
        }
        // Attach a back edge to the root, then a second parent to the first child.
        for source in [0,1] {
            let invalid = tree(&parents, Some(source));
            let err = load_gltf_from_slice(invalid.as_bytes()).unwrap_err().to_string();
            prop_assert!(err.contains("cycle") || err.contains("multiple parents"), "{}", err);
        }
    }

    #[test]
    fn texture_slot_follows_source_index_color_space_and_uv_override(
        skipped in 1usize..9, repetitions in 1usize..32, uv in 1u32..256, slot in 0usize..5
    ) {
        let placeholder = r#"{"uri":"external.png"},"#.repeat(skipped);
        let data = "AQID".repeat(repetitions);
        let field = ["baseColorTexture","metallicRoughnessTexture","normalTexture","occlusionTexture","emissiveTexture"][slot];
        let doc = |base, coord: &str| {
            let entry = format!(r#""{field}":{{"index":0,"texCoord":{base},
                "extensions":{{"KHR_texture_transform":{{"texCoord":{coord},"offset":[0.25,0.5]}}}}}}"#);
            let field = if slot <= 1 { format!(r#""pbrMetallicRoughness":{{{entry}}}"#) } else { entry };
            format!(r#"{{"asset":{{"version":"2.0"}},"extensionsUsed":["KHR_texture_transform"],
                "images":[{placeholder}{{"uri":"data:image/png;base64,{data}"}}],
                "textures":[{{"source":{skipped}}}],"materials":[{{{field}}}]}}"#)
        };
        let asset = budgeted(doc(uv, "0").as_bytes());
        prop_assert_eq!(asset.images.len(), skipped+1);
        prop_assert!(asset.images[..skipped].iter().all(|i| i.bytes.is_empty()));
        let image = &asset.images[skipped];
        prop_assert_eq!(&image.bytes, &[1u8,2,3].repeat(repetitions));
        prop_assert_eq!(image.srgb, matches!(slot,0|4));
        let m = &asset.materials[0];
        let indices = [m.base_color_texture,m.metallic_roughness_texture,m.normal_texture,m.occlusion_texture,m.emissive_texture];
        prop_assert_eq!(indices[slot], Some(skipped as u32));
        let transforms = [m.base_color_uv_transform,m.orm_uv_transform,m.normal_uv_transform,m.orm_uv_transform,m.emissive_uv_transform];
        prop_assert_eq!(transforms[slot].offset, [0.25,0.5]);
        for unsupported in [uv.to_string(), "0.5".into(), "-1".into()] {
            let invalid = doc(0, &unsupported);
            let msg = load_gltf_from_slice(invalid.as_bytes()).unwrap_err().to_string();
            prop_assert!(msg.contains("TEXCOORD_0") || msg.contains("nonnegative integer"));
        }
    }

    #[test]
    fn topology_keeps_winding_skips_degenerates_and_isolates_default_material(
        raw in prop::collection::vec(0u8..16, 3..45), bad in 16u8..=255, lines in 0u8..4
    ) {
        for mode in [5u8, 6] {
            let loaded = budgeted(&primitive(&raw, mode));
            prop_assert_eq!(loaded.nodes[0].material_indices.as_slice(), &[1]);
            prop_assert_eq!(loaded.materials[1].name.as_str(), "DefaultGltfMaterial");
            let mut expected = Vec::new();
            for i in 2..raw.len() {
                let mut tri = [if mode == 6 {raw[0]} else {raw[i-2]}, raw[i-1], raw[i]];
                if mode == 5 && i % 2 == 1 { tri.swap(0,1); }
                if tri.into_iter().collect::<HashSet<_>>().len() == 3 {
                    expected.extend(tri.map(u32::from));
                }
            }
            prop_assert_eq!(&loaded.meshes[0].indices, &expected);
        }
        prop_assert!(load_gltf_from_slice(&primitive(&raw, lines)).is_err());
        let mut invalid = raw;
        invalid[1] = bad;
        prop_assert!(load_gltf_from_slice(&primitive(&invalid, 5)).is_err());
    }

    #[test]
    fn sparse_animation_slots_isolate_skins_and_step_at_key_boundaries(
        count in 2usize..9,
        mut clips in prop::collection::vec((any::<usize>(), any::<bool>()), 1..18),
        sample in 0u16..512,
    ) {
        for (target, _) in &mut clips { *target %= count; }
        let asset = budgeted(&animations(count, &clips, false));
        prop_assert_eq!(asset.animations.len(), clips.len());
        prop_assert_eq!(asset.skin_animations.len(), count);
        for (skin, table) in asset.skin_animations.iter().enumerate() {
            prop_assert_eq!(table.slot_count(), clips.len());
            prop_assert_eq!(table.active_clip_count(), clips.iter().filter(|c| c.0 == skin).count());
            for (index, &(target, step)) in clips.iter().enumerate() {
                let clip = table.get(index);
                prop_assert_eq!(clip.is_some(), target == skin);
                for t in [sample as f32 / 256., 1.] {
                    let pose = asset.skeletons[skin].evaluate_skin_matrices(clip, t);
                    let x = if skin != target {0.} else if step {t.floor()*4.} else {t*4.};
                    prop_assert_eq!(pose[0].w_axis.truncate(), Vec3::X*x);
                }
            }
        }
        let cubic = load_gltf_from_slice(&animations(count, &clips, true)).unwrap_err();
        prop_assert!(cubic.to_string().contains("CUBICSPLINE"));
        clips[0].0 = count; // one more node exists, but it is not in any skin
        let msg = load_gltf_from_slice(&animations(count, &clips, false)).unwrap_err().to_string();
        prop_assert!(msg.contains("non-joint"));
    }

    #[test]
    fn weighted_joint_indices_must_fit_both_the_skin_and_the_gpu_palette(
        count in 2u16..64, unused in 64u16..=u16::MAX,
        vertex in 0usize..3, lane in 0usize..4, numerator in 1u8..=255,
    ) {
        let mut joints = [[0u16; 4]; 3];
        let mut weights = [[1., 0., 0., 0.]; 3];
        let fraction = f32::from(numerator) / 256.;
        weights[vertex] = [0.; 4];
        weights[vertex][lane] = fraction;
        weights[vertex][(lane+1)%4] = 1. - fraction;
        // An unused index may lie outside both the skin and the hardware palette.
        joints[vertex][(lane+2)%4] = unused;
        for size in [count, 64] {
            joints[vertex][lane] = size - 1;
            let asset = load_gltf_from_slice(&skinned_triangle(size, joints, weights)).unwrap();
            let v = &asset.meshes[0].vertices[vertex];
            prop_assert_eq!(v.joints[lane], size - 1);
            prop_assert_eq!(v.weights, weights[vertex]);
        }
        for (bad, reason) in [(count, "out of bounds for skin"), (64, "GPU skin palette limit"),
                              (unused, "GPU skin palette limit")] {
            joints[vertex][lane] = bad;
            let err = load_gltf_from_slice(&skinned_triangle(count, joints, weights)).unwrap_err();
            prop_assert!(err.to_string().contains(reason), "{}", err);
        }
        joints[vertex][lane] = count - 1;
        for bad in [-fraction, f32::INFINITY, f32::NAN] {
            weights[vertex][lane] = bad;
            let err = load_gltf_from_slice(&skinned_triangle(count, joints, weights)).unwrap_err();
            prop_assert!(err.to_string().contains("non-finite or negative skin weights"));
        }
    }

    #[test]
    fn reverse_joint_chains_resolve_iteratively_and_enforce_the_palette_limit(
        translations in prop::collection::vec(-8i8..9, 2..80),
    ) {
        let n = translations.len();
        let joints = translations.iter().enumerate().map(|(i,&x)| Joint {
            name: format!("j{i}"), parent: (i+1 < n).then_some(i+1), inverse_bind_matrix: Mat4::IDENTITY,
            rest_translation: Vec3::X*x as f32, rest_rotation: Quat::IDENTITY, rest_scale: Vec3::ONE,
        }).collect();
        let mut rig = Skeleton { name: String::new(), joints };
        let poses = rig.evaluate_skin_matrices(None, 0.);
        let mut sum = 0.;
        for i in (0..n).rev() {
            sum += translations[i] as f32;
            prop_assert_eq!(poses[i].w_axis.truncate(), Vec3::X*sum);
        }
        rig.joints[n-1].parent = Some(0);
        let cyclic = rig.evaluate_skin_matrices(None, 0.);
        prop_assert_eq!(cyclic.len(), n);
        prop_assert!(cyclic.iter().all(Mat4::is_finite));

        for count in [n, MAX_GPU_SKIN_JOINTS, MAX_GPU_SKIN_JOINTS + 1] {
            let nodes = vec!["{}"; count].join(",");
            let ids = (0..count).collect::<Vec<_>>();
            let doc = format!(r#"{{"asset":{{"version":"2.0"}},"nodes":[{nodes}],"skins":[{{"joints":{ids:?}}}]}}"#);
            prop_assert_eq!(load_gltf_from_slice(doc.as_bytes()).is_ok(), count <= MAX_GPU_SKIN_JOINTS);
        }
    }

    #[test]
    fn oversized_sparse_positions_fail_during_preflight(
        n in (gltf_loader::MAX_GLTF_VERTICES+1)..=u32::MAX as usize,
    ) {
        let doc = format!(r#"{{"asset":{{"version":"2.0"}},"nodes":[{{"mesh":0}}],
            "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}}}}]}}],
            "buffers":[{{"byteLength":16}}],
            "bufferViews":[{{"buffer":0,"byteLength":4}},{{"buffer":0,"byteOffset":4,"byteLength":12}}],
            "accessors":[{{"count":{n},"componentType":5126,"type":"VEC3","min":[0,0,0],"max":[0,0,0],
            "sparse":{{"count":1,"indices":{{"bufferView":0,"componentType":5125}},"values":{{"bufferView":1}}}}}}]
        }}"#);
        let err = load_gltf_from_slice(&glb(&doc,&[0;16])).unwrap_err();
        prop_assert!(err.to_string().contains("exceeds import budget"));
    }
}

fn chunk(id: u16, body: &[u8]) -> Vec<u8> {
    let mut chunk = id.to_le_bytes().to_vec();
    chunk.extend(((body.len() + 6) as u32).to_le_bytes());
    chunk.extend(body);
    chunk
}

// MeshSerializer_v1.100, shared positions only. Position.x identifies each source row.
fn shared_mesh(indices: &[u16], wide: bool, copies: usize) -> Vec<u8> {
    let positions = (0..32)
        .flat_map(|i| [i as f32, 0., 0.])
        .flat_map(f32::to_le_bytes)
        .collect::<Vec<_>>();
    let mut buffer = vec![0, 0, 12, 0];
    buffer.extend(chunk(0x5210, &positions));
    let mut geometry = 32u32.to_le_bytes().to_vec();
    geometry.extend(chunk(
        0x5100,
        &chunk(0x5110, &[0, 0, 2, 0, 1, 0, 0, 0, 0, 0]),
    ));
    geometry.extend(chunk(0x5200, &buffer));
    let mut mesh = vec![0];
    mesh.extend(chunk(0x5000, &geometry));
    let mut sub = b"Shared\n\x01".to_vec();
    sub.extend((indices.len() as u32).to_le_bytes());
    sub.push(u8::from(wide));
    for &i in indices {
        if wide {
            sub.extend(u32::from(i).to_le_bytes());
        } else {
            sub.extend(i.to_le_bytes());
        }
    }
    mesh.extend(chunk(0x4000, &sub).repeat(copies));
    let mut bytes = b"\x00\x10[MeshSerializer_v1.100]\n".to_vec();
    bytes.extend(chunk(0x3000, &mesh));
    bytes
}

fn ktx(payload: &[u8], width: u32, srgb: bool) -> Vec<u8> {
    let mut bytes = vec![0u8; 104];
    bytes[..12].copy_from_slice(&texture::KTX2_IDENTIFIER);
    bytes[12] = if srgb { 43 } else { 37 };
    bytes[16] = 1;
    bytes[20..24].copy_from_slice(&width.to_le_bytes());
    bytes[24] = 1;
    bytes[36] = 1;
    bytes[40] = 1;
    bytes[80] = 104;
    bytes[88..96].copy_from_slice(&(payload.len() as u64).to_le_bytes());
    bytes[96..104].copy_from_slice(&(u64::from(width) * 4).to_le_bytes());
    bytes.extend(payload);
    bytes
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn shared_mesh_compacts_only_referenced_vertices(
        tris in prop::collection::vec(prop::array::uniform3(0u16..32), 1..12),
        copies in 1usize..7, wide in any::<bool>(), bad in 32u16..=u16::MAX,
    ) {
        let mut indices = tris.into_iter().flatten().collect::<Vec<_>>();
        let unique = indices.iter().collect::<HashSet<_>>().len();
        let bytes = shared_mesh(&indices, wide, copies);
        let parsed = parse_ogre_binary_mesh(&bytes).unwrap();
        prop_assert_eq!(parsed.len(), copies);
        for mesh in parsed {
            prop_assert_eq!(mesh.vertices.len(), unique);
            let restored = mesh.indices.iter().map(|i| mesh.vertices[*i as usize].position[0] as u16).collect::<Vec<_>>();
            prop_assert_eq!(&restored, &indices);
        }
        prop_assert!(parse_ogre_binary_mesh(&bytes[..bytes.len()-1]).is_err());
        indices[1] = bad;
        prop_assert!(parse_ogre_binary_mesh(&shared_mesh(&indices, wide, 1)).is_err());
    }

    #[test]
    fn shared_mesh_enforces_submesh_budget(count in 253usize..261, wide in any::<bool>()) {
        let bytes = shared_mesh(&[2,1,2], wide, count);
        prop_assert_eq!(parse_ogre_binary_mesh(&bytes).is_ok(), count <= 256);
    }

    #[test]
    fn ktx_level_zero_must_fit_after_the_index(
        pixels in prop::collection::vec(any::<[u8;4]>(), 1..40),
        srgb in any::<bool>(), bad_count in 128u32..=u32::MAX,
    ) {
        let payload = pixels.concat();
        let mut bytes = ktx(&payload, pixels.len() as u32, srgb);
        let tex = TextureData::from_ktx2_bytes("generated", &bytes).unwrap();
        prop_assert_eq!(tex.format == TextureFormat::Rgba8UnormSrgb, srgb);
        prop_assert_eq!(&tex.bytes, &payload);
        for offset in [103u64,105,u64::MAX - payload.len() as u64 + 1] {
            bytes[80..88].copy_from_slice(&offset.to_le_bytes());
            prop_assert!(parse_ktx2_levels(&bytes).is_err());
        }
        bytes[80..88].copy_from_slice(&104u64.to_le_bytes());
        bytes[40..44].copy_from_slice(&bad_count.to_le_bytes());
        prop_assert!(parse_ktx2_levels(&bytes).is_err());
    }

    #[cfg(feature = "ktx2-transcode")]
    #[test]
    fn zstd_level_matches_the_declared_decoded_size(
        pixels in prop::collection::vec(any::<[u8;4]>(), 1..50), srgb in any::<bool>(),
    ) {
        let payload = pixels.concat();
        let len = payload.len() as u64;
        // One single-segment Zstd frame with a raw final block.
        let mut zstd = 0xfd2fb528u32.to_le_bytes().to_vec();
        zstd.extend([0x20,len as u8]);
        zstd.extend(&((len << 3) | 1).to_le_bytes()[..3]);
        zstd.extend(&payload);
        let mut bytes = ktx(&zstd, pixels.len() as u32, srgb);
        bytes[44] = texture::KTX2_SUPERCOMPRESSION_ZSTD as u8;
        let decode = |data: &[u8]| TextureData::from_ktx2_bytes_transcoded("generated", data, Ktx2TranscodeTarget::Rgba8);
        let tex = decode(&bytes).unwrap();
        prop_assert_eq!(tex.bytes, payload);
        prop_assert_eq!(tex.format == TextureFormat::Rgba8UnormSrgb, srgb);
        for invalid in [len-1, len+1, texture::MAX_KTX2_UNCOMPRESSED_BYTES as u64 + len] {
            bytes[96..104].copy_from_slice(&invalid.to_le_bytes());
            prop_assert!(decode(&bytes).is_err());
        }
    }

    #[test]
    fn quoted_script_names_survive_compact_braces_and_comments(
        part in "[A-Za-z0-9]{1,15}", quota in 2usize..9000, color in 0u16..257,
        separator in prop::sample::select(vec![" ", "\t", "\n", " // } ignored\r\n"]),
    ) {
        let name = format!("圖層 {part} // {{ material }}");
        let value = color as f32 / 256.;
        let script = |kind: &str, body: &str| format!(r#"{kind}{separator}"{name}"{{{separator}{body}{separator}}} // trailing"#);
        let body = format!("technique{{pass{{diffuse {value} 0 1 1}}}}");
        let mats = parse_ogre_material_script(&script("material", &body)).unwrap();
        prop_assert_eq!(mats.len(), 1);
        prop_assert_eq!(&mats[0].name, &name);
        prop_assert_eq!(mats[0].base_color, [value,0.,1.,1.]);
        let particles = format!("quota {quota} emitter Point{{emission_rate 40}}");
        let systems = parse_ogre_particle_script(&script("particle_system", &particles)).unwrap();
        prop_assert_eq!(&systems[0].name, &name);
        prop_assert_eq!(systems[0].quota, quota);
        let defs = parse_ogre_compositor_script(&script("compositor", "technique{shadows off}")).unwrap();
        prop_assert_eq!(&defs[0].name, &name);
        prop_assert!(!defs[0].shadows_enabled);
    }

    #[test]
    fn nonfinite_morph_weights_do_not_pollute_other_targets(
        weight in -2f32..2., bad in prop_oneof![Just(f32::NAN),Just(f32::INFINITY),Just(f32::NEG_INFINITY)],
    ) {
        let mut mesh = MeshData::morphed_cube("face");
        let expected = mesh.morphed_vertices(&[weight]);
        mesh.morph_targets.push(mesh.morph_targets[0].clone());
        for weights in [[bad,weight], [weight,bad]] {
            let actual = mesh.evaluate_morphed(&weights);
            prop_assert_eq!(actual.vertices.len(), expected.len());
            for (v,r) in actual.vertices.iter().zip(&expected) {
                prop_assert_eq!((v.position,v.normal), (r.position,r.normal));
            }
        }
    }
}

// Use fewer samples for the deep classic rigs. They exercise the XML importer's
// separate inverse-bind path before the per-draw GPU palette limit is applied.
proptest! {
    #![proptest_config(ProptestConfig { cases: 6, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn deep_classic_rigs_resolve_reverse_links_cycles_and_exact_attribute_names(
        count in 4096usize..8192, x in 1i32..8, cycle in any::<bool>(),
    ) {
        use std::fmt::Write;
        let mut xml = String::from("<skeleton><bones>");
        for i in 0..count {
            write!(xml, r#"<bone id="{i}" name="n{i}"><position qx="99" x="{x}" y="0" z="0"/></bone>"#).unwrap();
        }
        xml.push_str("</bones><bonehierarchy>");
        for i in 0..count-1 {
            write!(xml, r#"<boneparent bone="n{i}" parent="n{}"/>"#, i+1).unwrap();
        }
        if cycle {
            write!(xml, r#"<boneparent bone="n{}" parent="n0"/>"#, count-1).unwrap();
        }
        xml.push_str("</bonehierarchy></skeleton>");
        let (rig, _) = parse_ogre_skeleton_xml(&xml).unwrap();
        prop_assert_eq!(rig.joints.len(), count);
        let neutral = rig.evaluate_skin_matrices(None, 0.);
        for (i,joint) in rig.joints.iter().enumerate() {
            prop_assert_eq!(joint.rest_translation.x, x as f32);
            prop_assert_eq!(joint.inverse_bind_matrix.w_axis.x, -(x as f32) * (count-i) as f32);
            prop_assert_eq!(neutral[i], Mat4::IDENTITY);
        }
    }
}
