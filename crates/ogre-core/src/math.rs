pub use glam::{EulerRot, Mat4, Quat, Vec3, Vec4};

/// Helper for building right-handed perspective projection matrices compatible with wgpu NDC [0, 1].
pub fn perspective_rh_wgpu(fov_y_radians: f32, aspect_ratio: f32, z_near: f32, z_far: f32) -> Mat4 {
    Mat4::perspective_rh(fov_y_radians, aspect_ratio, z_near, z_far)
}
