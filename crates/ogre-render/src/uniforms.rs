use crate::compositor::CompositorConfig;
use bytemuck::{Pod, Zeroable};
use ogre_assets::{AlphaMode, PbrMaterial};
use ogre_core::{Camera, Light, LightType, Mat4, Vec3};

pub const MAX_LIGHTS: usize = 4;
pub const MAX_SKIN_JOINTS: usize = 64;
const _: () = assert!(MAX_SKIN_JOINTS == ogre_assets::MAX_GPU_SKIN_JOINTS);
pub const SHADOW_CASCADE_COUNT: usize = 3;
/// Total shadow atlas tiles: 3 directional CSM cascades + 1 primary spot light perspective tile.
pub const SHADOW_ATLAS_TILES: usize = SHADOW_CASCADE_COUNT + 1;
pub const SHADOW_TILE_SIZE: u32 = 512;
pub const SHADOW_ATLAS_WIDTH: u32 = SHADOW_TILE_SIZE * (SHADOW_ATLAS_TILES as u32);
pub const SHADOW_ATLAS_HEIGHT: u32 = SHADOW_TILE_SIZE;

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

/// 16-byte aligned single cascade matrix bound with dynamic offset during the CSM shadow pass.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct ShadowCascadeUniform {
    pub light_view_proj: [[f32; 4]; 4],
}

impl ShadowCascadeUniform {
    pub fn from_matrix(mat: Mat4) -> Self {
        Self {
            light_view_proj: mat.to_cols_array_2d(),
        }
    }
}

/// 16-byte aligned camera + 3-cascade CSM + primary spot shadow + skybox uniform buffer (`464 bytes`).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct CameraUniform {
    pub view_proj: [[f32; 4]; 4],
    pub inv_view_proj: [[f32; 4]; 4],
    pub cascade_vp: [[[f32; 4]; 4]; SHADOW_CASCADE_COUNT],
    pub spot_vp: [[f32; 4]; 4],
    /// x = split0, y = split1, z = split2, w = cascade count (3.0)
    pub cascade_splits: [f32; 4],
    /// x = spot_shadow_enabled (0/1), y = spot_light_slot (0..3), z = spot_bias, w = 0
    pub spot_shadow_info: [f32; 4],
    pub camera_pos: [f32; 4],
    pub camera_forward: [f32; 4],
    /// x = skybox_roughness (0..1), y = skybox_enabled (0/1), z = 0, w = 0
    pub skybox_params: [f32; 4],
}

impl CameraUniform {
    pub fn from_camera(
        camera: &Camera,
        cascade_vps: [Mat4; SHADOW_CASCADE_COUNT],
        splits: [f32; SHADOW_CASCADE_COUNT],
    ) -> Self {
        Self::from_camera_full(
            camera,
            cascade_vps,
            splits,
            None,
            &CompositorConfig::default(),
        )
    }

    pub fn from_camera_full(
        camera: &Camera,
        cascade_vps: [Mat4; SHADOW_CASCADE_COUNT],
        splits: [f32; SHADOW_CASCADE_COUNT],
        spot_shadow: Option<(usize, Mat4)>,
        compositor: &CompositorConfig,
    ) -> Self {
        let forward = (camera.target - camera.position).normalize_or_zero();
        let fwd = if forward.length_squared() > 1e-4 {
            forward
        } else {
            Vec3::NEG_Z
        };
        let vp = camera.view_projection_matrix();
        let inv_vp = vp.inverse();
        let inv_vp = if inv_vp.is_finite() {
            inv_vp
        } else {
            Mat4::IDENTITY
        };
        let (spot_vp, spot_shadow_info) = match spot_shadow {
            Some((slot, mat)) => (mat.to_cols_array_2d(), [1.0, slot as f32, 0.0018, 0.0]),
            None => (Mat4::IDENTITY.to_cols_array_2d(), [0.0, 0.0, 0.0018, 0.0]),
        };
        Self {
            view_proj: vp.to_cols_array_2d(),
            inv_view_proj: inv_vp.to_cols_array_2d(),
            cascade_vp: [
                cascade_vps[0].to_cols_array_2d(),
                cascade_vps[1].to_cols_array_2d(),
                cascade_vps[2].to_cols_array_2d(),
            ],
            spot_vp,
            cascade_splits: [splits[0], splits[1], splits[2], SHADOW_CASCADE_COUNT as f32],
            spot_shadow_info,
            camera_pos: [camera.position.x, camera.position.y, camera.position.z, 1.0],
            camera_forward: [fwd.x, fwd.y, fwd.z, 0.0],
            skybox_params: [
                compositor.skybox_roughness.clamp(0.0, 1.0),
                if compositor.skybox_enabled { 1.0 } else { 0.0 },
                0.0,
                0.0,
            ],
        }
    }
}

// Keep the shadow camera and lighting cone on the same finite parameters.
// Bound the inner angle first so a wide cone cannot invert the outer interval.
fn spot_parameters(range: f32, inner: f32, outer: f32) -> (f32, f32, f32) {
    let range = if range.is_finite() {
        range.max(0.1)
    } else {
        0.1
    };
    let inner = if inner.is_finite() {
        inner.clamp(0.01, 1.5)
    } else {
        0.01
    };
    let outer = if outer.is_finite() {
        outer.clamp(inner + 0.01, 1.56)
    } else {
        inner + 0.01
    };
    (range, inner, outer)
}

/// Computes the perspective shadow view-projection matrix for a [`LightType::Spot`] light.
pub fn compute_spot_light_vp(light: &Light) -> Mat4 {
    let (range, outer_angle_rad) = match light.light_type {
        LightType::Spot {
            range,
            inner_angle_rad,
            outer_angle_rad,
        } => {
            let (range, _, outer) = spot_parameters(range, inner_angle_rad, outer_angle_rad);
            (range.max(0.5), outer.clamp(0.08, 1.52))
        }
        _ => (20.0, 0.785),
    };
    let dir = light.direction.normalize_or_zero();
    let dir = if dir.length_squared() > 1e-4 {
        dir
    } else {
        Vec3::NEG_Y
    };
    let up = if dir.y.abs() > 0.95 { Vec3::Z } else { Vec3::Y };
    let view = Mat4::look_at_rh(light.position, light.position + dir, up);
    let fov_y = (outer_angle_rad * 2.0).clamp(0.16, std::f32::consts::PI - 0.08);
    let near = (range * 0.01).clamp(0.05, 0.5);
    let proj = Mat4::perspective_rh(fov_y, 1.0, near, range);
    proj * view
}

/// Returns the ordered GPU light slot (`0..MAX_LIGHTS`) and reference for the primary spot light,
/// matching [`LightArrayUniform`]'s directional-first slot ordering.
pub fn primary_spot_light_slot(lights: &[Light]) -> Option<(usize, &Light)> {
    let primary_dir_idx = lights
        .iter()
        .position(|l| matches!(l.light_type, LightType::Directional));
    let ordered_iter = primary_dir_idx
        .into_iter()
        .chain((0..lights.len()).filter(|&i| Some(i) != primary_dir_idx));
    for (slot, idx) in ordered_iter.take(MAX_LIGHTS).enumerate() {
        let light = &lights[idx];
        if matches!(light.light_type, LightType::Spot { .. }) {
            return Some((slot, light));
        }
    }
    None
}

/// Computes a single orthographic directional shadow projection matrix centered on the origin.
pub fn compute_directional_light_vp(light: Option<&Light>) -> Mat4 {
    compute_ortho_light_vp(light, Vec3::ZERO, 12.0, 40.0)
}

/// Computes 3 tightly fitted Cascaded Shadow Map (CSM) directional light view-projection matrices
/// covering near (`0..8m`), mid (`8..22m`), and far (`22..55m`) ranges along the camera forward axis.
pub fn compute_csm_light_vps(
    camera: &Camera,
    light: Option<&Light>,
) -> ([Mat4; SHADOW_CASCADE_COUNT], [f32; SHADOW_CASCADE_COUNT]) {
    let splits = [8.0_f32, 22.0_f32, 55.0_f32];
    let radii = [5.5_f32, 14.0_f32, 32.0_f32];
    let forward = (camera.target - camera.position).normalize_or_zero();
    let fwd = if forward.length_squared() > 1e-4 {
        forward
    } else {
        Vec3::NEG_Z
    };

    let centers = [
        camera.target,
        camera.position + fwd * 12.0,
        camera.position + fwd * 26.0,
    ];

    let vps = [
        compute_ortho_light_vp(light, centers[0], radii[0], 36.0),
        compute_ortho_light_vp(light, centers[1], radii[1], 64.0),
        compute_ortho_light_vp(light, centers[2], radii[2], 120.0),
    ];
    (vps, splits)
}

fn compute_ortho_light_vp(light: Option<&Light>, center: Vec3, radius: f32, depth: f32) -> Mat4 {
    let dir = light
        .map(|l| l.direction.normalize_or_zero())
        .filter(|d| d.length_squared() > 1e-4)
        .unwrap_or_else(|| Vec3::new(-0.5, -1.0, -0.4).normalize());
    let eye = center - dir * (depth * 0.5);
    let up = if dir.y.abs() > 0.95 { Vec3::Z } else { Vec3::Y };
    let view = Mat4::look_at_rh(eye, center, up);
    let proj = Mat4::orthographic_rh(-radius, radius, -radius, radius, 0.5, depth);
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

/// 16-byte aligned PBR material uniform (`288 bytes`, WebGL 2 compliant).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct MaterialUniform {
    pub base_color: [f32; 4],
    pub emissive_metallic: [f32; 4],
    /// x = roughness, y = normal_scale, z = occlusion_strength, w = alpha_cutoff (< 0 disabled)
    pub pbr_params: [f32; 4],
    /// x = clearcoat, y = clearcoat_roughness, z = double_sided (0/1),
    /// w = texture flags (bits 0..5), region mode (bit 6), unlit flag (bit 7)
    pub clearcoat_params: [f32; 4],
    pub regions: [[f32; 4]; 4],
    pub layers: [[f32; 4]; 5],
    /// Per-channel `KHR_texture_transform` `[offset.x, offset.y, scale.x, scale.y]`
    /// ordered as `[albedo, normal, orm, emissive]`.
    pub uv_transforms: [[f32; 4]; 4],
    /// Per-channel `KHR_texture_transform` rotation in radians `[albedo, normal, orm, emissive]`.
    pub uv_rotations: [f32; 4],
}

impl MaterialUniform {
    pub fn from_pbr(mat: &PbrMaterial) -> Self {
        let alpha_cutoff = match mat.alpha_mode {
            AlphaMode::Mask { cutoff } => cutoff,
            _ => -1.0,
        };
        let mut flags = 0u32;
        if mat.regions.is_some() {
            flags |= 64;
        }
        if mat.unlit {
            flags |= 128;
        }
        let pack_uv = |t: ogre_assets::TextureTransform| -> [f32; 4] {
            [t.offset[0], t.offset[1], t.scale[0], t.scale[1]]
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
            clearcoat_params: [
                mat.clearcoat.clamp(0.0, 1.0),
                mat.clearcoat_roughness.clamp(0.04, 1.0),
                if mat.double_sided { 1.0 } else { 0.0 },
                flags as f32,
            ],
            regions: mat.regions.unwrap_or_default(),
            layers: mat.layers.unwrap_or_default(),
            uv_transforms: [
                pack_uv(mat.base_color_uv_transform),
                pack_uv(mat.normal_uv_transform),
                pack_uv(mat.orm_uv_transform),
                pack_uv(mat.emissive_uv_transform),
            ],
            uv_rotations: [
                mat.base_color_uv_transform.rotation,
                mat.normal_uv_transform.rotation,
                mat.orm_uv_transform.rotation,
                mat.emissive_uv_transform.rotation,
            ],
        }
    }
}

/// 16-byte aligned Dual Kawase Bloom pass uniform (`16 bytes`).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct BloomUniform {
    /// x = 1/src_w, y = 1/src_h, z = threshold, w = radius_scale
    pub params: [f32; 4],
}

/// 16-byte aligned single GPU light entry (`64 bytes`, supports Directional, Point, and Spot cone).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct GpuLight {
    /// xyz = position, w = kind (0 = Directional, 1 = Point, 2 = Spot)
    pub pos_type: [f32; 4],
    /// xyz = direction, w = range
    pub dir_range: [f32; 4],
    /// rgb = color, w = intensity
    pub color_intensity: [f32; 4],
    /// x = inner_cone_cos, y = outer_cone_cos, z = 0, w = 0
    pub spot_params: [f32; 4],
}

impl Default for GpuLight {
    fn default() -> Self {
        Self {
            pos_type: [0.0; 4],
            dir_range: [-0.4, -1.0, -0.3, 0.0],
            color_intensity: [0.0; 4],
            spot_params: [0.9, 0.7, 0.0, 0.0],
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
    /// x = shadows_enabled (0/1), y = shadow_bias, z = ibl_intensity, w = env_preset
    pub shadow_params: [f32; 4],
}

impl LightArrayUniform {
    /// Legacy slice-only API retains the default light when no lights are supplied.
    pub fn from_scene(lights: &[Light], ambient: Vec3, compositor: &CompositorConfig) -> Self {
        Self::from_lights(lights, ambient, compositor, true)
    }

    pub fn from_scene_manager(
        scene: &ogre_core::SceneManager,
        compositor: &CompositorConfig,
    ) -> Self {
        Self::from_lights(
            scene.lights(),
            scene.ambient_light(),
            compositor,
            scene.uses_default_light(),
        )
    }

    fn from_lights(
        lights: &[Light],
        ambient: Vec3,
        compositor: &CompositorConfig,
        use_default_light: bool,
    ) -> Self {
        let mut entries = [GpuLight::default(); MAX_LIGHTS];
        let mut count = 0usize;

        // Place the primary directional light in slot 0 so `pbr.wgsl` (`i == 0u && is_directional`)
        // always aligns with the CSM shadow pass regardless of light insertion order.
        let primary_dir_idx = lights
            .iter()
            .position(|l| matches!(l.light_type, LightType::Directional));
        let ordered_iter = primary_dir_idx
            .into_iter()
            .chain((0..lights.len()).filter(|&i| Some(i) != primary_dir_idx));

        for idx in ordered_iter.take(MAX_LIGHTS) {
            let l = &lights[idx];
            let (kind, range, inner_cos, outer_cos) = match l.light_type {
                LightType::Directional => (0.0, 0.0, 1.0, 0.0),
                LightType::Point { range } => (1.0, range.max(0.1), 1.0, 0.0),
                LightType::Spot {
                    range,
                    inner_angle_rad,
                    outer_angle_rad,
                } => {
                    let (range, inner, outer) =
                        spot_parameters(range, inner_angle_rad, outer_angle_rad);
                    (2.0, range, inner.cos(), outer.cos())
                }
            };
            entries[count] = GpuLight {
                pos_type: [l.position.x, l.position.y, l.position.z, kind],
                dir_range: [l.direction.x, l.direction.y, l.direction.z, range],
                color_intensity: [l.color.x, l.color.y, l.color.z, l.intensity],
                spot_params: [inner_cos, outer_cos, 0.0, 0.0],
            };
            count += 1;
        }

        if count == 0 && use_default_light {
            entries[0] = GpuLight {
                pos_type: [0.0, 0.0, 0.0, 0.0],
                dir_range: [-0.5, -1.0, -0.4, 0.0],
                color_intensity: [1.0, 1.0, 1.0, 1.2],
                spot_params: [1.0, 0.0, 0.0, 0.0],
            };
            count = 1;
        }

        Self {
            lights: entries,
            ambient_count: [ambient.x, ambient.y, ambient.z, count as f32],
            shadow_params: [
                if compositor.shadows_enabled && count > 0 {
                    1.0
                } else {
                    0.0
                },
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
        assert_eq!(size_of::<ShadowCascadeUniform>() % 16, 0);
        assert_eq!(size_of::<ModelUniform>() % 16, 0);
        assert_eq!(size_of::<MaterialUniform>(), 288);
        assert_eq!(std::mem::offset_of!(MaterialUniform, regions), 64);
        assert_eq!(size_of::<BloomUniform>(), 16);
        assert_eq!(size_of::<GpuLight>() % 16, 0);
        assert_eq!(size_of::<LightArrayUniform>() % 16, 0);
        assert_eq!(size_of::<CompositorUniform>() % 16, 0);
        assert_eq!(size_of::<SkinUniform>() % 16, 0);
        assert!(size_of::<SkinUniform>() <= 16_384);
    }

    #[test]
    fn clearing_lights_suppresses_the_default_until_new_lights_are_set() {
        let mut scene = ogre_core::SceneManager::new("Lights");
        let cfg = CompositorConfig::default();
        let uniform =
            |scene: &ogre_core::SceneManager| LightArrayUniform::from_scene_manager(scene, &cfg);
        assert!(!scene.set_lights_packed(&[0.0; 7]));
        assert_eq!(uniform(&scene).ambient_count[3], 1.0);
        scene.set_ambient_light(Vec3::splat(0.2));
        assert!(scene.set_lights_packed(&[]));
        let off = uniform(&scene);
        assert_eq!(off.ambient_count, [0.2, 0.2, 0.2, 0.0]);
        assert_eq!(off.shadow_params[0], 0.0);
        assert_eq!(off.lights[0].color_intensity, [0.0; 4]);
        scene.create_light(Light::directional("Key", Vec3::NEG_Y, Vec3::ONE, 3.0));
        assert_eq!(uniform(&scene).lights[0].color_intensity[3], 3.0);
        assert!(scene.set_lights_packed(&[]));
        assert_eq!(uniform(&scene).ambient_count[3], 0.0);
    }

    #[test]
    fn places_primary_directional_light_in_slot_zero_for_csm() {
        let point = Light {
            name: "Accent".to_string(),
            light_type: LightType::Point { range: 10.0 },
            position: Vec3::new(1.0, 2.0, 3.0),
            direction: Vec3::NEG_Y,
            color: Vec3::new(1.0, 0.2, 0.2),
            intensity: 2.0,
        };
        let sun = Light::directional(
            "Sun",
            Vec3::new(-0.5, -1.0, -0.3),
            Vec3::new(0.9, 0.95, 1.0),
            1.5,
        );

        let u = LightArrayUniform::from_scene(
            &[point, sun],
            Vec3::splat(0.1),
            &CompositorConfig::default(),
        );
        assert_eq!(u.ambient_count[3], 2.0);
        // Slot 0 must be Directional (kind == 0.0) so CSM matches `i == 0u` in pbr.wgsl.
        assert_eq!(u.lights[0].pos_type[3], 0.0);
        assert!((u.lights[0].color_intensity[0] - 0.9).abs() < 1e-5);
        // Slot 1 holds the Point light (kind == 1.0).
        assert_eq!(u.lights[1].pos_type[3], 1.0);
    }
}
