use crate::compositor::CompositorConfig;
use bytemuck::{Pod, Zeroable};
use ogre_assets::{AlphaMode, PbrMaterial};
use ogre_core::{Camera, Light, LightType, Mat4, Vec3};

pub const MAX_LIGHTS: usize = 4;
pub const MAX_SKIN_JOINTS: usize = 64;

/// 16-byte aligned GPU skeletal joint matrix palette (`64 * 64 = 4096 bytes`, WebGL 2 compliant).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct SkinUniform {
    pub joints: [[[f32; 4]; 4]; MAX_SKIN_JOINTS],
}

impl Default for SkinUniform {
    fn default() -> Self {
        Self::identity()
    }
}

impl SkinUniform {
    pub fn identity() -> Self {
        Self {
            joints: [Mat4::IDENTITY.to_cols_array_2d(); MAX_SKIN_JOINTS],
        }
    }

    pub fn from_matrices(matrices: &[Mat4]) -> Self {
        let mut uniform = Self::identity();
        for (dst, src) in uniform.joints.iter_mut().zip(matrices.iter()) {
            *dst = src.to_cols_array_2d();
        }
        uniform
    }
}

/// 16-byte aligned camera + directional shadow matrix uniform buffer.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct CameraUniform {
    pub view_proj: [[f32; 4]; 4],
    pub light_view_proj: [[f32; 4]; 4],
    pub camera_pos: [f32; 4],
}

impl CameraUniform {
    pub fn from_camera(camera: &Camera, light_view_proj: Mat4) -> Self {
        Self {
            view_proj: camera.view_projection_matrix().to_cols_array_2d(),
            light_view_proj: light_view_proj.to_cols_array_2d(),
            camera_pos: [camera.position.x, camera.position.y, camera.position.z, 1.0],
        }
    }
}

/// Computes an orthographic directional shadow projection matrix centered on the origin.
pub fn compute_directional_light_vp(light: Option<&Light>) -> Mat4 {
    let dir = light
        .map(|l| l.direction.normalize_or_zero())
        .filter(|d| d.length_squared() > 1e-4)
        .unwrap_or_else(|| Vec3::new(-0.5, -1.0, -0.4).normalize());
    let eye = -dir * 14.0;
    let up = if dir.y.abs() > 0.95 { Vec3::Z } else { Vec3::Y };
    let view = Mat4::look_at_rh(eye, Vec3::ZERO, up);
    let proj = Mat4::orthographic_rh(-12.0, 12.0, -12.0, 12.0, 0.5, 40.0);
    proj * view
}

/// 16-byte aligned single model transform uniform (retained for compatibility/tests).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct ModelUniform {
    pub model: [[f32; 4]; 4],
}

impl ModelUniform {
    pub fn from_matrix(world_matrix: Mat4) -> Self {
        Self {
            model: world_matrix.to_cols_array_2d(),
        }
    }
}

/// 16-byte aligned PBR material uniform.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct MaterialUniform {
    pub base_color: [f32; 4],
    pub emissive_metallic: [f32; 4],
    /// x = roughness, y = normal_scale, z = occlusion_strength, w = alpha_cutoff (< 0 disabled)
    pub pbr_params: [f32; 4],
}

impl MaterialUniform {
    pub fn from_pbr(mat: &PbrMaterial) -> Self {
        let alpha_cutoff = match mat.alpha_mode {
            AlphaMode::Mask { cutoff } => cutoff,
            _ => -1.0,
        };
        Self {
            base_color: mat.base_color,
            emissive_metallic: [
                mat.emissive[0],
                mat.emissive[1],
                mat.emissive[2],
                mat.metallic,
            ],
            pbr_params: [
                mat.roughness.clamp(0.04, 1.0),
                mat.normal_scale,
                mat.occlusion_strength,
                alpha_cutoff,
            ],
        }
    }
}

/// 16-byte aligned single GPU light entry.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct GpuLight {
    /// xyz = position, w = kind (0 = Directional, 1 = Point, 2 = Spot)
    pub pos_type: [f32; 4],
    /// xyz = direction, w = range
    pub dir_range: [f32; 4],
    /// rgb = color, w = intensity
    pub color_intensity: [f32; 4],
}

impl Default for GpuLight {
    fn default() -> Self {
        Self {
            pos_type: [0.0; 4],
            dir_range: [-0.4, -1.0, -0.3, 0.0],
            color_intensity: [0.0; 4],
        }
    }
}

/// 16-byte aligned multi-light array (up to 4 lights) + ambient + shadow/IBL controls.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct LightArrayUniform {
    pub lights: [GpuLight; MAX_LIGHTS],
    /// rgb = ambient color, w = active light count
    pub ambient_count: [f32; 4],
    /// x = shadows_enabled (0/1), y = shadow_bias, z = ibl_intensity, w = unused
    pub shadow_params: [f32; 4],
}

impl LightArrayUniform {
    pub fn from_scene(lights: &[Light], ambient: Vec3, compositor: &CompositorConfig) -> Self {
        let mut entries = [GpuLight::default(); MAX_LIGHTS];
        let mut count = 0usize;

        for l in lights.iter().take(MAX_LIGHTS) {
            let (kind, range) = match l.light_type {
                LightType::Directional => (0.0, 0.0),
                LightType::Point { range } => (1.0, range.max(0.1)),
                LightType::Spot { range, .. } => (2.0, range.max(0.1)),
            };
            entries[count] = GpuLight {
                pos_type: [l.position.x, l.position.y, l.position.z, kind],
                dir_range: [l.direction.x, l.direction.y, l.direction.z, range],
                color_intensity: [l.color.x, l.color.y, l.color.z, l.intensity],
            };
            count += 1;
        }

        if count == 0 {
            entries[0] = GpuLight {
                pos_type: [0.0, 0.0, 0.0, 0.0],
                dir_range: [-0.5, -1.0, -0.4, 0.0],
                color_intensity: [1.0, 1.0, 1.0, 1.2],
            };
            count = 1;
        }

        Self {
            lights: entries,
            ambient_count: [ambient.x, ambient.y, ambient.z, count as f32],
            shadow_params: [
                if compositor.shadows_enabled { 1.0 } else { 0.0 },
                0.0025,
                compositor.ibl_intensity,
                (compositor.environment as u32) as f32,
            ],
        }
    }
}

/// 16-byte aligned Compositor post-processing parameters.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct CompositorUniform {
    /// x = exposure, y = bloom_intensity, z = fxaa_enabled, w = tone_mapping_enabled
    pub params: [f32; 4],
    /// x = 1/width, y = 1/height, z = apply_manual_srgb (1.0 when surface is non-sRGB)
    pub texel_size: [f32; 4],
}

impl CompositorUniform {
    pub fn from_config(
        cfg: &CompositorConfig,
        width: u32,
        height: u32,
        surface_is_srgb: bool,
    ) -> Self {
        Self {
            params: [
                cfg.exposure,
                cfg.bloom_intensity,
                if cfg.fxaa_enabled { 1.0 } else { 0.0 },
                if cfg.tone_mapping_enabled { 1.0 } else { 0.0 },
            ],
            texel_size: [
                1.0 / (width.max(1) as f32),
                1.0 / (height.max(1) as f32),
                if surface_is_srgb { 0.0 } else { 1.0 },
                0.0,
            ],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::size_of;

    #[test]
    fn uniforms_are_16_byte_aligned_for_webgl2() {
        assert_eq!(size_of::<CameraUniform>() % 16, 0);
        assert_eq!(size_of::<ModelUniform>() % 16, 0);
        assert_eq!(size_of::<MaterialUniform>() % 16, 0);
        assert_eq!(size_of::<GpuLight>() % 16, 0);
        assert_eq!(size_of::<LightArrayUniform>() % 16, 0);
        assert_eq!(size_of::<CompositorUniform>() % 16, 0);
        assert_eq!(size_of::<SkinUniform>() % 16, 0);
        assert!(size_of::<SkinUniform>() <= 16_384);
    }
}
