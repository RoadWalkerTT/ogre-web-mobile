//! Host-side tests exercise the real WASM facade without a GPU or a JS runtime.
use super::*;
use proptest::prelude::*;

fn engine() -> WasmOgreEngine {
    WasmOgreEngine::new("properties".into(), 800, 600)
}

// Off-origin vertices, a non-identity transform, a reserved texture and a skin.
// Omitting scene roots still imports the resources and must produce a rollback ID.
fn asset(translation: i32, rooted: bool) -> String {
    let roots = if rooted { "0" } else { "" };
    format!(
        r#"{{
        "asset":{{"version":"2.0"}}, "scenes":[{{"nodes":[{roots}]}}],
        "nodes":[{{"mesh":0, "translation":[{translation},0,0]}}],
        "skins":[{{"joints":[0]}}],
        "images":[{{"mimeType":"image/png","uri":"data:image/png;base64,AQID"}}],
        "textures":[{{"source":0}}],"materials":[{{"normalTexture":{{"index":0}}}}],
        "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}},"material":0}}]}}],
        "accessors":[{{"bufferView":0,"componentType":5126,"count":3,
                      "type":"VEC3","min":[9,-1,0],"max":[11,1,0]}}],
        "bufferViews":[{{"buffer":0,"byteLength":36}}],
        "buffers":[{{"byteLength":36,"uri":"data:application/octet-stream;base64,AAAQQQAAgL8AAAAAAAAwQQAAgL8AAAAAAAAgQQAAgD8AAAAA"}}]
    }}"#
    )
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn rollback_reclaims_only_owned_slots_and_decoded_bytes(
        actions in prop::collection::vec((any::<bool>(), any::<bool>(), 1u32..16, any::<u8>()), 4..28),
    ) {
        let mut e = engine();
        let baseline_nodes = e.active_node_count();
        let mut next = 0;
        let mut live = Vec::<(u64, u32, bool, u32, u32)>::new();
        for (insert, rooted, width, selector) in actions {
            if insert || live.is_empty() {
                let before = e.resident_asset_bytes();
                prop_assert_eq!(e.load_gltf_bytes(asset(3, rooted).as_bytes()).unwrap(), 1);
                let id = e.take_last_gltf_import_id();
                prop_assert!(id > next);
                next = id;
                prop_assert_eq!(e.take_last_gltf_import_id(), 0);
                prop_assert_eq!(e.take_last_gltf_spawned_root_nodes().len(), usize::from(rooted));
                prop_assert!(e.take_last_gltf_spawned_root_nodes().is_empty());
                let slot = e.gltf_imports[&id].textures[0];
                prop_assert!(live.iter().all(|row| row.1 != slot));
                let pixels = vec![selector; (width * 4) as usize];
                e.replace_gltf_import_texture_rgba(id, slot, width, 1, &pixels, false).unwrap();
                let charge = e.resident_asset_bytes() - before;
                live.push((id, slot, rooted, charge, width * 4));
            } else {
                let (id, _, _, _, _) = live.remove(selector as usize % live.len());
                prop_assert!(e.rollback_gltf_import(id) > 0);
                prop_assert_eq!(e.rollback_gltf_import(id), 0);
            }
            let n = live.len() as u32;
            prop_assert_eq!(e.active_node_count(), baseline_nodes + live.iter().filter(|row| row.2).count() as u32);
            prop_assert_eq!(e.active_mesh_count(), BUILTIN_MESH_COUNT as u32 + n);
            prop_assert_eq!(e.active_material_count(), BUILTIN_MATERIAL_COUNT as u32 + n);
            prop_assert_eq!(e.active_texture_count(), BUILTIN_TEXTURE_COUNT as u32 + n);
            prop_assert_eq!(e.skeleton_count(), n);
            prop_assert_eq!(e.resident_asset_bytes(), live.iter().map(|row| row.3).sum::<u32>());
            prop_assert_eq!(e.resident_decoded_texture_bytes(), live.iter().map(|row| row.4).sum::<u32>());
            prop_assert_eq!(e.pending_embedded_image_count(), n);
            for (index, &(owner, slot, _, _, bytes)) in live.iter().enumerate() {
                prop_assert_eq!(e.pending_embedded_image_meta(index as u32), format!("{slot}|image/png|0"));
                prop_assert_eq!(e.pending_embedded_image_bytes(index as u32), [1, 2, 3]);
                prop_assert_eq!(e.gltf_imports[&owner].textures.as_slice(), &[slot]);
                prop_assert_eq!(e.textures[slot as usize].bytes.len() as u32, bytes);
                let material = e.gltf_imports[&owner].materials[0].0 as usize;
                prop_assert_eq!(e.materials[material].normal_texture, Some(slot));
            }
        }
        for (id, ..) in live { e.rollback_gltf_import(id); }
        prop_assert_eq!((e.resident_asset_bytes(), e.resident_decoded_texture_bytes()), (0,0));
        prop_assert_eq!(e.meshes.len(), BUILTIN_MESH_COUNT);
        prop_assert_eq!(e.materials.len(), BUILTIN_MATERIAL_COUNT);
        prop_assert_eq!(e.textures.len(), BUILTIN_TEXTURE_COUNT);
        prop_assert!(e.skeletons.is_empty() && e.gltf_imports.is_empty() && e.pending_embedded_images.is_empty());
    }

    #[test]
    fn deleting_an_ancestor_reclaims_nested_imports_once(depth in 2usize..12, cut in any::<usize>(), rollback in any::<bool>()) {
        let mut e = engine();
        let mut parent = e.root_scene_node();
        let mut stack = Vec::new();
        let doc = asset(0, true);
        for _ in 0..depth {
            let before = e.resident_asset_bytes();
            e.instantiate_gltf_bytes(parent, doc.as_bytes()).unwrap();
            parent = e.take_last_gltf_spawned_root_nodes()[0];
            stack.push((parent, e.take_last_gltf_import_id(), before));
        }
        let at = cut % depth;
        let (node, id, bytes) = stack[at];
        if rollback {
            prop_assert!(e.rollback_gltf_import(id) > 0);
        } else {
            prop_assert_eq!(e.destroy_node_subtree(node), (depth-at) as u32);
        }
        prop_assert_eq!(e.resident_asset_bytes(), bytes);
        prop_assert_eq!(e.gltf_imports.len(), at);
        prop_assert_eq!(e.skeleton_count(), at as u32);
        for &(node, id, _) in &stack[at..] {
            prop_assert_eq!(e.rollback_gltf_import(id), 0);
            prop_assert_eq!(e.destroy_node_subtree(node), 0);
        }
        for &(node, id, _) in &stack[..at] {
            prop_assert!(e.gltf_imports.contains_key(&id));
            prop_assert!(e.scene.nodes().is_valid(NodeHandle::from_u64(node)));
        }
    }

    #[test]
    fn off_origin_bounds_move_with_the_mesh(x in -100i32..100, z in 2f32..5.0) {
        let mut e = engine();
        e.load_gltf_bytes(asset(x, true).as_bytes()).unwrap();
        for (center, visible) in [(x + 10, true), (x, false), (x + 10, true)] {
            e.set_camera_position(center as f32, 0., z);
            e.set_camera_target(center as f32, 0., 0.);
            prop_assert_eq!(e.step_frame().unwrap(), u32::from(visible));
            prop_assert_eq!(!e.pick_entity_at_screen(0.5, 0.5).is_empty(), visible);
        }
    }

    #[test]
    fn independent_skin_seek_is_repeatable(
        times in prop::collection::vec(0f32..3., 2..10), slot in any::<usize>(), dt in 0f32..2.,
    ) {
        let mut e = engine();
        for i in 0..times.len() {
            e.spawn_skinned_beam(e.root_scene_node(), i as f32, 0., 0., 0).unwrap();
        }
        let snapshot = |e: &WasmOgreEngine| (1..=times.len() as u32)
            .map(|id| e.skin_matrices(id)).collect::<Vec<_>>();
        let seek = |e: &mut WasmOgreEngine| {
            for (i, &t) in times.iter().enumerate() {
                assert_eq!(e.seek_animation(t, Some(i as u32 + 1)), 3);
            }
        };
        seek(&mut e);
        let poses = snapshot(&e);
        let index = slot % times.len();
        e.seek_animation(0.25, Some(index as u32 + 1));
        for (i, pose) in snapshot(&e).iter().enumerate() {
            if i != index { prop_assert_eq!(pose, &poses[i]); }
        }
        e.step_animation(dt);
        seek(&mut e);
        for bad in [f32::NAN, f32::INFINITY, -1.] {
            prop_assert_eq!(e.seek_animation(bad, None), 0);
        }
        prop_assert_eq!(e.seek_animation(1., Some(0)), 0);
        prop_assert_eq!(e.seek_animation(1., Some(times.len() as u32 + 1)), 0);
        prop_assert_eq!(snapshot(&e), poses);
    }
}
