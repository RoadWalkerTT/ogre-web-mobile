pub mod camera;
pub mod entity;
pub mod error;
pub mod frustum;
pub mod handle;
pub mod light;
pub mod math;
pub mod physics;
pub mod scene_manager;
pub mod scene_node;

pub use camera::{Camera, CameraHandle, ProjectionType};
pub use entity::{Entity, EntityHandle, LodLevel, MaterialId, MeshId};
pub use error::CoreError;
pub use frustum::{Aabb, Frustum, Ray};
pub use handle::Handle;
pub use light::{Light, LightHandle, LightType};
pub use math::{EulerRot, Mat4, Quat, Vec3, Vec4};
pub use physics::{PhysicsWorld, RigidBodyDesc, SimplePhysicsWorld};
pub use scene_manager::{CullingStats, RayHit, RenderableInstance, SceneManager};
pub use scene_node::{NodeHandle, TransformStorage};

#[cfg(all(test, not(target_arch = "wasm32")))]
mod properties;
