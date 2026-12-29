use super::{ColliderShape, RapierBodyDesc, RapierPhysicsWorld};
use ogre_core::{Mat4, NodeHandle, PhysicsWorld, Quat, SceneManager, Vec3};
use proptest::prelude::*;

fn body(node: NodeHandle, position: Vec3, rotation: Quat) -> RapierBodyDesc {
    RapierBodyDesc {
        node,
        position,
        rotation,
        velocity: Vec3::ZERO,
        shape: ColliderShape::Cuboid {
            half_extents: Vec3::splat(0.5),
        },
        mass: 1.,
        restitution: 0.,
        friction: 0.5,
        is_static: true,
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn tracked_poses_round_trip_through_scaled_ancestors_in_either_registration_order(
        x in -20f32..20., y in -20f32..20., yaw in -3f32..3., pitch in -3f32..3.,
        scale in 0.2f32..4., local in 0.1f32..3., reversed in any::<bool>(),
    ) {
        let mut scene = SceneManager::new("nested");
        let p = scene.create_scene_node(scene.root_scene_node(), "parent").unwrap();
        let joint = scene.create_scene_node(p, "joint").unwrap();
        let child = scene.create_scene_node(joint, "body").unwrap();
        let authored = Vec3::new(local, 1., 2.);
        scene.nodes_mut().set_scale(p, Vec3::splat(scale)).unwrap();
        scene.nodes_mut().set_position(joint, Vec3::Y).unwrap();
        scene.nodes_mut().set_scale(child, authored).unwrap();
        let a = body(p, Vec3::new(x, y, 1.), Quat::from_rotation_y(yaw));
        let b = body(child, Vec3::new(y, -x, 3.), Quat::from_rotation_z(pitch));
        let mut world = RapierPhysicsWorld::new(Vec3::ZERO);
        for desc in if reversed { [b, a] } else { [a, b] } {
            world.add_shaped_body(desc);
        }
        for _ in 0..2 {
            world.sync_to_scene(&mut scene);
            scene.update_scene_graph();
            for (desc, local_scale) in [(a, Vec3::ONE), (b, authored)] {
                let expected = Mat4::from_scale_rotation_translation(local_scale * scale, desc.rotation, desc.position);
                let actual = scene.nodes().world_matrix(desc.node).unwrap();
                prop_assert!(actual.abs_diff_eq(expected, 0.0002));
            }
        }
    }

    #[test]
    fn unsupported_ancestor_or_retired_handle_preserves_authored_pose(
        size in 0.5f32..3., angle in 0.25f32..1.25, x in 1f32..20.,
    ) {
        let mut scene = SceneManager::new("invalid");
        let p = scene.create_scene_node(scene.root_scene_node(), "parent").unwrap();
        let child = scene.create_scene_node(p, "body").unwrap();
        scene.nodes_mut().set_position(child, Vec3::X * x).unwrap();
        let mut world = RapierPhysicsWorld::new(Vec3::ZERO);
        world.add_shaped_body(body(child, Vec3::Y, Quat::from_rotation_z(angle)));
        for sx in [0., -size, 2. * size] {
            scene.nodes_mut().set_scale(p, Vec3::new(sx, size, size)).unwrap();
            scene.update_scene_graph();
            let original = scene.nodes().world_matrix(child).unwrap();
            world.sync_to_scene(&mut scene);
            scene.update_scene_graph();
            prop_assert_eq!(scene.nodes().world_matrix(child).unwrap(), original);
        }
        scene.destroy_node_subtree(child).unwrap();
        let replacement = scene.create_scene_node(scene.root_scene_node(), "replacement").unwrap();
        prop_assert_eq!(replacement.index(), child.index());
        world.sync_to_scene(&mut scene);
        scene.update_scene_graph();
        prop_assert_eq!(scene.nodes().world_matrix(replacement).unwrap(), Mat4::IDENTITY);
    }

    #[test]
    fn raycasts_filter_standalone_ground_before_selecting_nearest_tracked_body(
        x in -10f32..10., height in 1f32..20., depth in 2f32..10.,
        speed in 0.1f32..100., reversed in any::<bool>()
    ) {
        let mut scene = SceneManager::new("ray");
        let root = scene.root_scene_node();
        let near = scene.create_scene_node(root, "near").unwrap();
        let far = scene.create_scene_node(root, "far").unwrap();
        let mut world = RapierPhysicsWorld::new(Vec3::ZERO);
        world.add_static_ground(0., 40.);
        let a = body(near, Vec3::new(x, -depth, 0.), Quat::IDENTITY);
        let b = body(far, Vec3::new(x, -depth-2., 0.), Quat::IDENTITY);
        for desc in if reversed { [b, a] } else { [a, b] } {
            world.add_shaped_body(desc);
        }
        world.step(1./60.);
        let origin = Vec3::new(x, height, 0.);
        let dir = Vec3::NEG_Y * speed;
        let distance = height + depth - 0.5;
        prop_assert!(world.raycast(origin + Vec3::X, dir, 50.).is_none());
        prop_assert!(world.raycast(origin, dir, distance - 0.01).is_none());
        let hit = world.raycast(origin, dir, 50.).unwrap();
        prop_assert_eq!(hit.node, near);
        prop_assert_eq!(hit.body_id, usize::from(reversed));
        prop_assert!((hit.distance - distance).abs() < 1e-4);
    }

    #[test]
    fn invalid_physics_inputs_cannot_move_a_fixed_body(
        bad in prop_oneof![Just(f32::NAN), Just(f32::INFINITY), Just(f32::NEG_INFINITY)],
        impulse in -1e4f32..1e4, zero in any::<bool>()
    ) {
        let scene = SceneManager::new("inputs");
        let mut world = RapierPhysicsWorld::new(Vec3::splat(bad));
        let mut desc = body(scene.root_scene_node(), Vec3::splat(bad),
            Quat::from_xyzw(0., 0., 0., if zero { 0. } else { bad }));
        desc.velocity = Vec3::splat(bad);
        desc.mass = bad;
        desc.shape = ColliderShape::CapsuleY { half_height: bad, radius: bad };
        let id = world.add_shaped_body(desc);
        world.apply_impulse(id, Vec3::splat(impulse));
        world.step(1./60.);
        prop_assert_eq!(world.body_transform(id), Some((Vec3::ZERO, Quat::IDENTITY)));
        prop_assert!(world.raycast(Vec3::X, Vec3::NEG_X, bad).is_none());
    }
}
