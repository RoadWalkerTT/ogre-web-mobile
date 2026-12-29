//! Optional Rapier 3D rigid-body physics backend implementing [`ogre_core::PhysicsWorld`].
//!
//! Kept as a standalone crate so default WebAssembly (`ogre-wasm`) bundles remain slim
//! (`< 400 KiB` gzip) while desktop, mobile, and physics-enabled web apps can opt in cleanly.

use ogre_core::{Mat4, NodeHandle, PhysicsWorld, Quat, RigidBodyDesc, SceneManager, Vec3};
use rapier3d::prelude::*;

/// Supported rigid-body collision primitives for [`RapierPhysicsWorld`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ColliderShape {
    Cuboid { half_extents: Vec3 },
    Ball { radius: f32 },
    CapsuleY { half_height: f32, radius: f32 },
}

/// Extended rigid-body descriptor supporting arbitrary collider shapes and initial rotation.
#[derive(Debug, Clone, Copy)]
pub struct RapierBodyDesc {
    pub node: NodeHandle,
    pub position: Vec3,
    pub rotation: Quat,
    pub velocity: Vec3,
    pub shape: ColliderShape,
    pub mass: f32,
    pub restitution: f32,
    pub friction: f32,
    pub is_static: bool,
}

/// Result of a world-space physics raycast query.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RapierRaycastHit {
    pub body_id: usize,
    pub node: NodeHandle,
    pub distance: f32,
    pub point: Vec3,
}

struct TrackedBody {
    node: NodeHandle,
    rb_handle: RigidBodyHandle,
}

/// Full Rapier 3D rigid-body solver synchronized with [`ogre_core::SceneManager`].
pub struct RapierPhysicsWorld {
    gravity: Vector,
    integration_parameters: IntegrationParameters,
    physics_pipeline: PhysicsPipeline,
    island_manager: IslandManager,
    broad_phase: DefaultBroadPhase,
    narrow_phase: NarrowPhase,
    bodies: RigidBodySet,
    colliders: ColliderSet,
    impulse_joints: ImpulseJointSet,
    multibody_joints: MultibodyJointSet,
    soft_bodies: SoftBodySet,
    ccd_solver: CCDSolver,
    tracked: Vec<TrackedBody>,
}

impl Default for RapierPhysicsWorld {
    fn default() -> Self {
        Self::new(Vec3::new(0.0, -9.81, 0.0))
    }
}

fn finite_vec3(v: Vec3, fallback: Vec3) -> Vec3 {
    if v.is_finite() {
        v
    } else {
        fallback
    }
}

fn finite_clamp(v: f32, lo: f32, hi: f32, fallback: f32) -> f32 {
    if v.is_finite() {
        v.clamp(lo, hi)
    } else {
        fallback
    }
}

impl RapierPhysicsWorld {
    /// Creates an empty Rapier 3D world with the given gravity vector.
    pub fn new(gravity: Vec3) -> Self {
        let g = finite_vec3(gravity, Vec3::new(0.0, -9.81, 0.0));
        Self {
            gravity: Vector::new(g.x, g.y, g.z),
            integration_parameters: IntegrationParameters::default(),
            physics_pipeline: PhysicsPipeline::new(),
            island_manager: IslandManager::new(),
            broad_phase: DefaultBroadPhase::new(),
            narrow_phase: NarrowPhase::new(),
            bodies: RigidBodySet::new(),
            colliders: ColliderSet::new(),
            impulse_joints: ImpulseJointSet::new(),
            multibody_joints: MultibodyJointSet::new(),
            soft_bodies: SoftBodySet::new(),
            ccd_solver: CCDSolver::new(),
            tracked: Vec::new(),
        }
    }

    /// Adds a fixed horizontal ground slab whose top surface lies at `y`.
    pub fn add_static_ground(&mut self, y: f32, half_extent_xz: f32) -> ColliderHandle {
        let half_thickness = 0.5;
        let y = if y.is_finite() { y } else { 0.0 };
        let extent = finite_clamp(half_extent_xz, 1.0, 10_000.0, 20.0);
        let collider = ColliderBuilder::cuboid(extent, half_thickness, extent)
            .translation(Vector::new(0.0, y - half_thickness, 0.0))
            .restitution(0.35)
            .friction(0.7)
            .build();
        self.colliders.insert(collider)
    }

    /// Inserts a shaped rigid body bound to `desc.node` and returns its body index.
    pub fn add_shaped_body(&mut self, desc: RapierBodyDesc) -> usize {
        let id = self.tracked.len();
        let pos = finite_vec3(desc.position, Vec3::ZERO);
        let vel = finite_vec3(desc.velocity, Vec3::ZERO);
        let rot = if desc.rotation.is_finite() && desc.rotation.length_squared() > 1e-8 {
            desc.rotation.normalize()
        } else {
            Quat::IDENTITY
        };
        let mass = finite_clamp(desc.mass, 0.01, 1_000_000.0, 1.0);
        let rb_builder = if desc.is_static {
            RigidBodyBuilder::fixed()
        } else {
            RigidBodyBuilder::dynamic()
                .linvel(Vector::new(vel.x, vel.y, vel.z))
                .additional_mass(mass)
        };
        let scaled_axis = rot.to_scaled_axis();
        let rb = rb_builder
            .translation(Vector::new(pos.x, pos.y, pos.z))
            .rotation(AngVector::new(scaled_axis.x, scaled_axis.y, scaled_axis.z))
            .user_data(id as u128)
            .build();
        let rb_handle = self.bodies.insert(rb);

        let collider_builder = match desc.shape {
            ColliderShape::Cuboid { half_extents } => {
                let he = finite_vec3(half_extents, Vec3::splat(0.5));
                ColliderBuilder::cuboid(
                    he.x.clamp(0.01, 10_000.0),
                    he.y.clamp(0.01, 10_000.0),
                    he.z.clamp(0.01, 10_000.0),
                )
            }
            ColliderShape::Ball { radius } => {
                ColliderBuilder::ball(finite_clamp(radius, 0.01, 10_000.0, 0.5))
            }
            ColliderShape::CapsuleY {
                half_height,
                radius,
            } => ColliderBuilder::capsule_y(
                finite_clamp(half_height, 0.01, 10_000.0, 0.5),
                finite_clamp(radius, 0.01, 10_000.0, 0.25),
            ),
        };
        let collider = collider_builder
            .restitution(finite_clamp(desc.restitution, 0.0, 1.0, 0.3))
            .friction(finite_clamp(desc.friction, 0.0, 2.0, 0.5))
            .user_data(id as u128)
            .build();
        self.colliders
            .insert_with_parent(collider, rb_handle, &mut self.bodies);

        self.tracked.push(TrackedBody {
            node: desc.node,
            rb_handle,
        });
        id
    }

    /// Returns the live world-space `(position, rotation)` of `body_id`.
    pub fn body_transform(&self, body_id: usize) -> Option<(Vec3, Quat)> {
        let entry = self.tracked.get(body_id)?;
        let rb = self.bodies.get(entry.rb_handle)?;
        let t = rb.translation();
        let r = rb.rotation();
        Some((
            Vec3::new(t.x, t.y, t.z),
            Quat::from_xyzw(r.x, r.y, r.z, r.w),
        ))
    }

    /// Number of scene-bound rigid bodies registered in this world.
    pub fn body_count(&self) -> usize {
        self.tracked.len()
    }

    /// Casts a world-space ray against tracked rigid-body colliders.
    pub fn raycast(&self, origin: Vec3, dir: Vec3, max_toi: f32) -> Option<RapierRaycastHit> {
        if !origin.is_finite() || !dir.is_finite() || !max_toi.is_finite() || max_toi <= 0.0 {
            return None;
        }
        let unit = dir.normalize_or_zero();
        if unit.length_squared() < 1e-6 {
            return None;
        }
        // Ground slabs and any other standalone colliders are not scene-bound
        // bodies. Filter them before casting so they cannot mask a tracked hit.
        let is_tracked = |_: ColliderHandle, collider: &Collider| {
            usize::try_from(collider.user_data)
                .ok()
                .and_then(|id| self.tracked.get(id))
                .is_some_and(|body| collider.parent() == Some(body.rb_handle))
        };
        let qp = self.broad_phase.as_query_pipeline(
            self.narrow_phase.query_dispatcher(),
            &self.bodies,
            &self.colliders,
            QueryFilter::default().predicate(&is_tracked),
        );
        let ray = Ray::new(
            Vector::new(origin.x, origin.y, origin.z),
            Vector::new(unit.x, unit.y, unit.z),
        );
        let (handle, toi) = qp.cast_ray(&ray, max_toi, true)?;
        let collider = self.colliders.get(handle)?;
        let body_id = usize::try_from(collider.user_data).ok()?;
        let tracked = self.tracked.get(body_id)?;
        let point = origin + unit * toi;
        Some(RapierRaycastHit {
            body_id,
            node: tracked.node,
            distance: toi,
            point,
        })
    }
}

impl PhysicsWorld for RapierPhysicsWorld {
    fn add_body(&mut self, desc: RigidBodyDesc) -> usize {
        let half = desc.half_height.max(0.05);
        self.add_shaped_body(RapierBodyDesc {
            node: desc.node,
            position: desc.position,
            rotation: Quat::IDENTITY,
            velocity: desc.velocity,
            shape: ColliderShape::Cuboid {
                half_extents: Vec3::splat(half),
            },
            mass: desc.mass,
            restitution: desc.restitution,
            friction: 0.5,
            is_static: desc.is_static,
        })
    }

    fn apply_impulse(&mut self, body_id: usize, impulse: Vec3) {
        if !impulse.is_finite() {
            return;
        }
        if let Some(entry) = self.tracked.get(body_id) {
            if let Some(rb) = self.bodies.get_mut(entry.rb_handle) {
                if rb.is_dynamic() {
                    rb.apply_impulse(Vector::new(impulse.x, impulse.y, impulse.z), true);
                }
            }
        }
    }

    fn step(&mut self, dt_sec: f32) {
        let dt = if dt_sec.is_finite() {
            dt_sec.clamp(0.0, 0.05)
        } else {
            0.0
        };
        if dt <= 0.0 {
            return;
        }
        self.integration_parameters.dt = dt;
        self.physics_pipeline.step(
            self.gravity,
            &self.integration_parameters,
            &mut self.island_manager,
            &mut self.broad_phase,
            &mut self.narrow_phase,
            &mut self.bodies,
            &mut self.colliders,
            &mut self.impulse_joints,
            &mut self.multibody_joints,
            &mut self.soft_bodies,
            &mut self.ccd_solver,
            &(),
            &(),
        );
    }

    /// Copies world-space physics poses into parent-relative scene transforms.
    ///
    /// Preserves authored local scale. Parents must have a finite invertible
    /// transform and the requested rotation must be representable as local TRS
    /// without shear or reflection. Nodes with unsupported parent transforms
    /// are left unchanged rather than writing an incorrect or non-finite pose.
    fn sync_to_scene(&self, scene: &mut SceneManager) {
        // Synchronize tracked parents before children even when bodies were
        // registered in reverse order. Refresh dirty ancestors at each depth.
        let mut ordered = Vec::with_capacity(self.tracked.len());
        for entry in &self.tracked {
            if !scene.nodes().is_valid(entry.node) {
                continue;
            }
            let mut depth = 0;
            let mut node = entry.node;
            while let Ok(Some(parent)) = scene.nodes().parent(node) {
                depth += 1;
                node = parent;
            }
            ordered.push((depth, entry));
        }
        ordered.sort_by_key(|(depth, _)| *depth);
        let mut last_depth = None;
        for (depth, entry) in ordered {
            if last_depth != Some(depth) {
                scene.update_scene_graph();
                last_depth = Some(depth);
            }
            let Some(rb) = self.bodies.get(entry.rb_handle) else {
                continue;
            };
            let parent_world = match scene.nodes().parent(entry.node) {
                Ok(Some(parent)) => match scene.nodes().world_matrix(parent) {
                    Ok(matrix) => matrix,
                    Err(_) => continue,
                },
                Ok(None) => Mat4::IDENTITY,
                Err(_) => continue,
            };
            let determinant = parent_world.determinant();
            if !parent_world.is_finite() || !determinant.is_finite() || determinant <= 0.0 {
                continue;
            }
            let t = rb.translation();
            let r = rb.rotation();
            let desired = Mat4::from_rotation_translation(
                Quat::from_xyzw(r.x, r.y, r.z, r.w),
                Vec3::new(t.x, t.y, t.z),
            );
            let local = parent_world.inverse() * desired;
            if !local.is_finite() {
                continue;
            }
            // A rigid body pose cannot encode shear. Check whether inverse
            // parent rotation can be represented by orthogonal local axes.
            let x = local.x_axis.truncate().normalize_or_zero();
            let y = local.y_axis.truncate().normalize_or_zero();
            let z = local.z_axis.truncate().normalize_or_zero();
            if [x, y, z].iter().any(|axis| axis.length_squared() < 0.99)
                || x.dot(y).abs() > 1e-4
                || x.dot(z).abs() > 1e-4
                || y.dot(z).abs() > 1e-4
            {
                continue;
            }
            let (_, rotation, position) = local.to_scale_rotation_translation();
            if !rotation.is_finite() || !position.is_finite() {
                continue;
            }
            let _ = scene.nodes_mut().set_position(entry.node, position);
            let _ = scene.nodes_mut().set_rotation(entry.node, rotation);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simulates_gravity_ground_collision_impulses_raycast_and_scene_sync() {
        let mut sm = SceneManager::new("RapierScene");
        let root = sm.root_scene_node();
        let node = sm.create_scene_node(root, "DynamicCrate").unwrap();

        let mut world = RapierPhysicsWorld::default();
        world.add_static_ground(0.0, 20.0);
        let id = world.add_body(RigidBodyDesc {
            node,
            position: Vec3::new(0.0, 3.0, 0.0),
            velocity: Vec3::ZERO,
            half_height: 0.5,
            mass: 1.0,
            restitution: 0.5,
            is_static: false,
        });

        for _ in 0..90 {
            world.step(1.0 / 60.0);
        }
        world.sync_to_scene(&mut sm);
        sm.update_scene_graph();

        let (pos, _rot) = world.body_transform(id).unwrap();
        assert!(
            pos.y >= 0.45 && pos.y <= 1.2,
            "expected dynamic crate resting/bouncing above ground, got y={}",
            pos.y
        );
        let mat = sm.nodes().world_matrix(node).unwrap();
        assert!((mat.transform_point3(Vec3::ZERO) - pos).length() < 1e-4);

        // Apply lateral impulse and verify body moves along +X.
        let x_before = pos.x;
        world.apply_impulse(id, Vec3::new(6.0, 0.0, 0.0));
        for _ in 0..20 {
            world.step(1.0 / 60.0);
        }
        let (after, _) = world.body_transform(id).unwrap();
        assert!(
            after.x > x_before + 0.1,
            "expected +X impulse displacement (before={x_before}, after={})",
            after.x
        );

        // Raycast from above straight down onto the crate must hit `id`.
        let hit = world
            .raycast(Vec3::new(after.x, 5.0, after.z), Vec3::NEG_Y, 10.0)
            .expect("raycast should hit dynamic crate");
        assert_eq!(hit.body_id, id);
        assert_eq!(hit.node, node);
    }

    fn fixed_body(world: &mut RapierPhysicsWorld, node: NodeHandle, pos: Vec3, rot: Quat) -> usize {
        world.add_shaped_body(RapierBodyDesc {
            node,
            position: pos,
            rotation: rot,
            velocity: Vec3::ZERO,
            shape: ColliderShape::Cuboid {
                half_extents: Vec3::splat(0.5),
            },
            mass: 1.0,
            restitution: 0.0,
            friction: 0.5,
            is_static: true,
        })
    }

    #[test]
    fn raycast_ignores_standalone_ground_and_finds_tracked_hits_behind_ground() {
        let mut sm = SceneManager::new("Raycast");
        let node = sm
            .create_scene_node(sm.root_scene_node(), "Tracked")
            .unwrap();
        let mut world = RapierPhysicsWorld::new(Vec3::ZERO);
        world.add_static_ground(0.0, 20.0);
        let id = fixed_body(&mut world, node, Vec3::new(4.0, -3.0, 0.0), Quat::IDENTITY);
        world.step(1.0 / 60.0);

        assert_eq!(id, 0);
        // Standalone ground must not alias the tracked body.
        assert!(world
            .raycast(Vec3::new(0.0, 2.0, 0.0), Vec3::NEG_Y, 10.0)
            .is_none());
        // Ground is also excluded before nearest-hit selection.
        let hit = world
            .raycast(Vec3::new(4.0, 2.0, 0.0), Vec3::NEG_Y, 10.0)
            .unwrap();
        assert_eq!(hit.node, node);
        assert_eq!(hit.body_id, id);
        assert!((hit.distance - 4.5).abs() < 1e-4);
    }

    #[test]
    fn sync_preserves_world_pose_with_translated_rotated_scaled_parent() {
        let mut sm = SceneManager::new("ParentSync");
        let parent = sm
            .create_scene_node(sm.root_scene_node(), "Parent")
            .unwrap();
        let child = sm.create_scene_node(parent, "Child").unwrap();
        let nodes = sm.nodes_mut();
        nodes
            .set_position(parent, Vec3::new(5.0, -2.0, 1.0))
            .unwrap();
        nodes
            .set_rotation(parent, Quat::from_rotation_y(0.8))
            .unwrap();
        nodes.set_scale(parent, Vec3::splat(2.5)).unwrap();
        nodes.set_scale(child, Vec3::splat(0.8)).unwrap();
        // No manual scene update before sync: ancestors must be refreshed internally.
        let mut world = RapierPhysicsWorld::new(Vec3::ZERO);
        let pos = Vec3::new(1.5, 4.0, -3.0);
        let rot = Quat::from_rotation_x(0.3);
        fixed_body(&mut world, child, pos, rot);
        world.sync_to_scene(&mut sm);
        sm.update_scene_graph();
        let mat = sm.nodes().world_matrix(child).unwrap();
        assert!((mat.transform_point3(Vec3::ZERO) - pos).length() < 1e-4);
        let (scale, actual, _) = mat.to_scale_rotation_translation();
        assert!(actual.dot(rot).abs() > 0.99999);
        assert!((scale - Vec3::splat(2.0)).length() < 1e-4);
    }

    #[test]
    fn sync_updates_tracked_ancestors_first_and_skips_unrepresentable_parent() {
        let mut sm = SceneManager::new("Nested");
        let parent = sm
            .create_scene_node(sm.root_scene_node(), "Parent")
            .unwrap();
        let child = sm.create_scene_node(parent, "Child").unwrap();
        let mut world = RapierPhysicsWorld::new(Vec3::ZERO);
        let child_pos = Vec3::new(4.0, 5.0, 6.0);
        let child_rot = Quat::from_rotation_z(0.5);
        fixed_body(&mut world, child, child_pos, child_rot); // registered first
        fixed_body(&mut world, parent, Vec3::new(1.0, 2.0, 3.0), Quat::IDENTITY);
        world.sync_to_scene(&mut sm);
        sm.update_scene_graph();
        let mat = sm.nodes().world_matrix(child).unwrap();
        assert!((mat.transform_point3(Vec3::ZERO) - child_pos).length() < 1e-4);
        assert!(mat.to_scale_rotation_translation().1.dot(child_rot).abs() > 0.99999);

        // Non-uniform parent scale with incompatible rotated child requires
        // shear; singular parents are also unsupported. Neither may corrupt pose.
        let local = sm.nodes().local_position(child).unwrap();
        for scale in [Vec3::new(2.0, 3.0, 1.0), Vec3::new(0.0, 1.0, 1.0)] {
            sm.nodes_mut().set_scale(parent, scale).unwrap();
            world.sync_to_scene(&mut sm);
            assert_eq!(sm.nodes().local_position(child).unwrap(), local);
            sm.update_scene_graph();
            assert!(sm.nodes().world_matrix(child).unwrap().is_finite());
        }
    }

    #[test]
    fn sanitizes_non_finite_inputs_zero_quaternions_and_static_impulses() {
        let mut sm = SceneManager::new("SanitizeScene");
        let root = sm.root_scene_node();
        let node = sm.create_scene_node(root, "StaticPillar").unwrap();

        let mut world = RapierPhysicsWorld::new(Vec3::new(f32::NAN, -9.81, 0.0));
        world.add_static_ground(f32::NAN, f32::INFINITY);
        let id = world.add_shaped_body(RapierBodyDesc {
            node,
            position: Vec3::new(f32::NAN, 1.0, 0.0),
            rotation: Quat::from_xyzw(0.0, 0.0, 0.0, 0.0),
            velocity: Vec3::splat(f32::INFINITY),
            shape: ColliderShape::CapsuleY {
                half_height: f32::NAN,
                radius: -5.0,
            },
            mass: f32::NAN,
            restitution: f32::NAN,
            friction: f32::INFINITY,
            is_static: true,
        });
        world.apply_impulse(id, Vec3::new(100.0, f32::NAN, 0.0));
        world.step(f32::NAN);
        world.step(-1.0);
        world.step(1.0 / 60.0);
        let (pos, rot) = world.body_transform(id).unwrap();
        assert!(pos.is_finite());
        assert!(rot.is_finite());
        assert!(world.raycast(Vec3::NAN, Vec3::NEG_Y, 10.0).is_none());
        assert!(world.raycast(Vec3::ZERO, Vec3::ZERO, 10.0).is_none());
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod properties;
