//! Regression properties compare the incremental scene with a full extraction.
use crate::*;
use proptest::prelude::*;

fn nonfinite() -> impl Strategy<Value = f32> {
    prop_oneof![Just(f32::NAN), Just(f32::INFINITY), Just(f32::NEG_INFINITY)]
}

fn row(n: i16) -> [f32; 10] {
    [f32::from(n), 2., 1., 0., 0., 0., 3., 1., 1., 1.]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, failure_persistence: None, ..ProptestConfig::default() })]
    #[test]
    fn initial_nonfinite_aspect_preserves_pickable_projection(invalid in nonfinite()) {
        let camera = Camera::new_perspective("camera", invalid);
        prop_assert!(camera.view_projection_matrix().inverse().is_finite());
        prop_assert!(camera.screen_point_to_ray(0.5, 0.5).direction.is_normalized());
    }
    #[test]
    fn destroyed_ancestor_reparents_entire_chain_without_leaking_reused_slots(
        depth in 2usize..256, shift in 1i16..500, edits in prop::collection::vec(-30i16..30, 1..30),
    ) {
        let mut tree = TransformStorage::new();
        let root = tree.root_handle();
        let ancestor = tree.create_child(root, "retired").unwrap();
        tree.set_position(ancestor, Vec3::Y * f32::from(shift)).unwrap();
        let mut parent = ancestor;
        let mut path = Vec::new();
        for i in 0..depth {
            let child = tree.create_child(parent, "joint").unwrap();
            tree.set_position(child, Vec3::X * f32::from(edits[i % edits.len()])).unwrap();
            path.push(child);
            parent = child;
        }
        tree.update_world_transforms();
        prop_assert!(tree.set_parent(ancestor, parent).is_err());
        tree.destroy_node(ancestor).unwrap();
        let replacement = tree.create_child(root, "new").unwrap();
        prop_assert_eq!(ancestor.index(), replacement.index());
        prop_assert!(tree.set_position(ancestor, Vec3::X).is_err());
        tree.set_position(replacement, Vec3::Z).unwrap();
        tree.update_world_transforms();
        prop_assert_eq!(tree.parent(path[0]).unwrap(), Some(root));
        let mut expected = Vec3::ZERO;
        for (i, node) in path.iter().enumerate() {
            expected.x += f32::from(edits[i % edits.len()]);
            prop_assert_eq!(tree.world_matrix(*node).unwrap().w_axis.truncate(), expected);
        }
        prop_assert_eq!(tree.update_world_transforms(), 0);
        prop_assert_eq!(tree.destroy_subtree(path[0]).unwrap().len(), depth);
        prop_assert!(path.iter().all(|&n| !tree.is_valid(n)));
        prop_assert_eq!(tree.active_node_count(), 2);
    }

    #[test]
    fn node_batches_validate_before_applying_last_duplicate(
        changes in prop::collection::vec((0usize..5, any::<i16>()), 2..30),
        bad_column in 0usize..10, invalid in nonfinite(),
    ) {
        let mut tree = TransformStorage::new();
        let nodes: Vec<_> = (0..5).map(|_| tree.create_child(tree.root_handle(), "part").unwrap()).collect();
        let handles: Vec<_> = changes.iter().map(|&(i,_)| nodes[i].to_u64()).collect();
        let mut data: Vec<_> = changes.iter().flat_map(|&(_, value)| row(value)).collect();
        let last = data.len() - 10;
        let saved = std::mem::replace(&mut data[last + bad_column], invalid);
        prop_assert!(tree.set_transforms(&handles, &data).is_err());
        prop_assert!(nodes.iter().all(|&n| tree.local_position(n).unwrap() == Vec3::ZERO));
        data[last + bad_column] = saved;
        tree.set_transforms(&handles, &data).unwrap();
        tree.update_world_transforms();
        for (i, &node) in nodes.iter().enumerate() {
            let position = changes.iter().rev().find(|(j, _)| i == *j)
                .map_or(Vec3::ZERO, |(_, value)| Vec3::from_slice(&row(*value)));
            prop_assert_eq!(tree.world_matrix(node).unwrap(), Mat4::from_translation(position));
        }
    }

    #[test]
    fn retained_visibility_matches_full_extraction_after_sparse_edits(
        edits in prop::collection::vec((0usize..8, 0u8..12, -18i16..20), 10..50)
    ) {
        let mut scene = SceneManager::new("test");
        scene.create_camera("main", 1.);
        let root = scene.root_scene_node();
        let group = scene.create_scene_node(root, "group").unwrap();
        let mut parts = Vec::new();
        for i in 0..8 {
            let node = scene.create_scene_node(group, "part").unwrap();
            let entity = scene.create_entity("model", MeshId(i), MaterialId(i % 3));
            scene.attach_entity_to_node(entity, node).unwrap();
            scene.set_entity_lods(entity, vec![
                LodLevel { max_distance: 100., mesh_id: MeshId(i + 10) },
                LodLevel { max_distance: 7., mesh_id: MeshId(i) },
            ]).unwrap();
            parts.push((node, entity));
        }
        scene.update_scene_graph();
        let mut rows = scene.collect_visible_renderables();
        rows.reverse();
        scene.retain_visible_frame();
        let mut changes = Vec::new();
        for (i, kind, x) in edits {
            let (node, entity) = parts[i];
            let enabled = x % 2 == 0;
            match kind {
                0..=2 => scene.nodes_mut().set_position(node, Vec3::X * f32::from(x)).unwrap(),
                3 => scene.nodes_mut().set_position(group, Vec3::Z * f32::from(x)).unwrap(),
                4 => scene.nodes_mut().set_parent(node, if enabled { root } else { group }).unwrap(),
                5 => scene.set_entity_skin(entity, enabled.then_some(1)).unwrap(),
                6 => scene.set_entity_cast_shadows(entity, enabled).unwrap(),
                7 => scene.set_frustum_culling_enabled(enabled),
                8 => scene.active_camera_mut().unwrap().position.x = f32::from(x),
                9 => {
                    scene.nodes_mut().translate(node, Vec3::Y).unwrap();
                    scene.pick_entity_at_screen(0.5, 0.5);
                }
                10 => scene.invalidate_visible_frame(),
                _ => {
                    scene.update_instances(&[entity.to_u64()], &[], false, &[i as u32], &[enabled.into()]).unwrap();
                }
            }
            if let Some(mut next) = scene.refresh_or_collect_visible_frame(&rows, &mut changes) {
                next.reverse();
                rows = next;
                scene.retain_visible_frame();
            } else {
                for &(index, matrix) in &changes {
                    rows[index].world_matrix = matrix;
                }
            }
            let stats = scene.last_culling_stats();
            let full = scene.collect_visible_renderables();
            prop_assert_eq!(stats, scene.last_culling_stats());
            prop_assert_eq!(rows.len(), full.len());
            let key = |r: &RenderableInstance| (r.entity, r.mesh_id, r.material_id, r.skin_index, r.cast_shadows, r.world_matrix);
            for (a, b) in rows.iter().rev().zip(&full) {
                prop_assert_eq!(key(a), key(b));
            }
        }
    }

    #[test]
    fn rollback_invalidates_handles_and_keeps_hidden_sibling_lods(
        count in 1usize..60, material in any::<u16>(), slot in 1u32..257
    ) {
        let mut scene = SceneManager::new("rollback");
        let root = scene.root_scene_node();
        let sibling = scene.create_scene_node(root, "sibling").unwrap();
        let survivor = scene.create_entity("hidden", MeshId(1), MaterialId(material.into()));
        scene.attach_entity_to_node(survivor, sibling).unwrap();
        scene.set_entity_skin(survivor, Some(slot)).unwrap();
        scene.set_entity_lods(survivor, vec![LodLevel { max_distance: 1., mesh_id: MeshId(2) }]).unwrap();
        scene.update_instances(&[survivor.to_u64()], &[], false, &[], &[0]).unwrap();
        let branch = scene.create_scene_node(root, "temporary").unwrap();
        let mut node = branch;
        let mut ids = Vec::new();
        for _ in 0..count {
            node = scene.create_scene_node(node, "piece").unwrap();
            let part = scene.create_entity("temporary", MeshId(9), MaterialId(90000));
            scene.attach_entity_to_node(part, node).unwrap();
            scene.set_entity_query(part, 2, "query".into());
            ids.push(part);
        }
        prop_assert_eq!(scene.destroy_node_subtree(branch).unwrap(), count + 1);
        prop_assert!(ids.iter().all(|&id| scene.entity_query(id).is_none()));
        let handles = [survivor.to_u64(), ids[0].to_u64()];
        prop_assert!(scene.update_instances(&handles, &[], false, &[4, 5], &[1, 1]).is_err());
        prop_assert!(scene.collect_renderables().is_empty());
        let (mesh, mat, skins) = scene.live_resource_references();
        prop_assert_eq!(mesh, [1, 2].into());
        prop_assert_eq!(mat, [u32::from(material)].into());
        prop_assert_eq!(skins, [slot].into());
    }

    #[test]
    fn degenerate_camera_stays_invertible_and_ignores_bad_lens_updates(
        x in -10f32..10., y in -10f32..10., aspect in 0.25f32..3.,
        invalid in nonfinite(), shift in -0.9f32..0.9,
    ) {
        let mut scene = SceneManager::new("camera");
        scene.create_camera("main", aspect);
        scene.update_active_camera_aspect(invalid);
        let camera = scene.active_camera_mut().unwrap();
        camera.position = Vec3::new(x, y, 0.);
        prop_assert!(camera.set_perspective(1., 0.1, 1e8, [shift, -shift]));
        let projection = camera.projection;
        prop_assert!(!camera.set_perspective(1., 0.1, 100., [invalid, 0.]));
        prop_assert_eq!(camera.projection, projection);
        for dir in [Vec3::ZERO, Vec3::Y, Vec3::NEG_Y, Vec3::X] {
            camera.target = camera.position + dir;
            camera.up = -dir;
            let vp = camera.view_projection_matrix();
            prop_assert!(vp.inverse().is_finite());
            let ray = camera.screen_point_to_ray(0.5 * (shift + 1.), 0.5 * (shift + 1.));
            let axis = if dir == Vec3::ZERO { Vec3::NEG_Z } else { dir };
            prop_assert!(ray.direction.dot(axis) > 0.99999);
            let ndc = vp.project_point3(ray.point_at(2.));
            prop_assert!((ndc.x - shift).abs() < 0.0001);
            prop_assert!((ndc.y + shift).abs() < 0.0001);
        }
    }
}
