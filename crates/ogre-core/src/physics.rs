use crate::math::Vec3;
use crate::scene_manager::SceneManager;
use crate::scene_node::NodeHandle;

/// Decoupled rigid-body description bound to a [`NodeHandle`].
#[derive(Debug, Clone, Copy)]
pub struct RigidBodyDesc {
    pub node: NodeHandle,
    pub position: Vec3,
    pub velocity: Vec3,
    pub half_height: f32,
    pub mass: f32,
    pub restitution: f32,
    pub is_static: bool,
}

/// Pluggable physics backend interface (allows swapping in `rapier3d` or custom solvers).
pub trait PhysicsWorld {
    fn add_body(&mut self, desc: RigidBodyDesc) -> usize;
    fn apply_impulse(&mut self, body_id: usize, impulse: Vec3);
    fn step(&mut self, dt_sec: f32);
    fn sync_to_scene(&self, scene: &mut SceneManager);
}

/// Zero-dependency built-in rigid-body solver with gravity, restitution floor bounce, and impulses.
#[derive(Debug, Clone)]
pub struct SimplePhysicsWorld {
    pub gravity: Vec3,
    pub floor_y: f32,
    bodies: Vec<RigidBodyDesc>,
}

impl Default for SimplePhysicsWorld {
    fn default() -> Self {
        Self {
            gravity: Vec3::new(0.0, -9.81, 0.0),
            floor_y: -1.55,
            bodies: Vec::new(),
        }
    }
}

impl SimplePhysicsWorld {
    pub fn body(&self, id: usize) -> Option<&RigidBodyDesc> {
        self.bodies.get(id)
    }

    pub fn body_count(&self) -> usize {
        self.bodies.len()
    }
}

impl PhysicsWorld for SimplePhysicsWorld {
    fn add_body(&mut self, desc: RigidBodyDesc) -> usize {
        let id = self.bodies.len();
        self.bodies.push(desc);
        id
    }

    fn apply_impulse(&mut self, body_id: usize, impulse: Vec3) {
        if let Some(body) = self.bodies.get_mut(body_id) {
            if !body.is_static && body.mass > 1e-5 {
                body.velocity += impulse / body.mass;
            }
        }
    }

    fn step(&mut self, dt_sec: f32) {
        let dt = dt_sec.clamp(0.0, 0.05);
        for body in &mut self.bodies {
            if body.is_static {
                continue;
            }
            body.velocity += self.gravity * dt;
            body.position += body.velocity * dt;

            let min_y = self.floor_y + body.half_height;
            if body.position.y < min_y {
                body.position.y = min_y;
                if body.velocity.y < 0.0 {
                    body.velocity.y = -body.velocity.y * body.restitution.clamp(0.0, 0.98);
                    body.velocity.x *= 0.96;
                    body.velocity.z *= 0.96;
                }
            }
        }
    }

    fn sync_to_scene(&self, scene: &mut SceneManager) {
        for body in &self.bodies {
            let _ = scene.nodes_mut().set_position(body.node, body.position);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simple_physics_simulates_gravity_floor_bounce_and_syncs_scene() {
        let mut sm = SceneManager::new("PhysicsScene");
        let root = sm.root_scene_node();
        let node = sm.create_scene_node(root, "FallingCrate").unwrap();

        let mut world = SimplePhysicsWorld {
            floor_y: 0.0,
            ..SimplePhysicsWorld::default()
        };
        let id = world.add_body(RigidBodyDesc {
            node,
            position: Vec3::new(0.0, 3.0, 0.0),
            velocity: Vec3::ZERO,
            half_height: 0.5,
            mass: 1.0,
            restitution: 0.6,
            is_static: false,
        });

        for _ in 0..40 {
            world.step(0.025);
        }
        world.sync_to_scene(&mut sm);
        sm.update_scene_graph();

        let body = world.body(id).unwrap();
        assert!(body.position.y >= 0.5 - 1e-4, "must not penetrate floor");
        let mat = sm.nodes().world_matrix(node).unwrap();
        assert!((mat.transform_point3(Vec3::ZERO) - body.position).length() < 1e-4);
    }
}
