#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AlphaMode {
    Opaque,
    Mask { cutoff: f32 },
    Blend,
}

/// Per-texture 2D UV affine transform aligned with glTF `KHR_texture_transform`.
/// Evaluated per specification as `T(offset) * R(rotation) * S(scale) * [u, v, 1]^T`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextureTransform {
    pub offset: [f32; 2],
    pub rotation: f32,
    pub scale: [f32; 2],
}

impl Default for TextureTransform {
    fn default() -> Self {
        Self {
            offset: [0.0, 0.0],
            rotation: 0.0,
            scale: [1.0, 1.0],
        }
    }
}

impl TextureTransform {
    pub fn is_identity(&self) -> bool {
        self.offset == [0.0, 0.0] && self.rotation == 0.0 && self.scale == [1.0, 1.0]
    }
}

/// Unified PBR Metallic-Roughness material IR aligned with glTF 2.0 and Ogre-Next HlmsPbs.
#[derive(Debug, Clone, PartialEq)]
pub struct PbrMaterial {
    pub name: String,
    pub base_color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
    pub clearcoat: f32,
    pub clearcoat_roughness: f32,
    pub emissive: [f32; 3],
    pub double_sided: bool,
    /// When `true` (`KHR_materials_unlit`), bypasses PBR lighting, IBL, and shadows.
    pub unlit: bool,
    pub alpha_mode: AlphaMode,
    pub depth_write: bool,
    pub normal_scale: f32,
    pub occlusion_strength: f32,
    pub base_color_texture: Option<u32>,
    pub normal_texture: Option<u32>,
    pub metallic_roughness_texture: Option<u32>,
    pub occlusion_texture: Option<u32>,
    pub emissive_texture: Option<u32>,
    pub base_color_uv_transform: TextureTransform,
    pub normal_uv_transform: TextureTransform,
    pub orm_uv_transform: TextureTransform,
    pub emissive_uv_transform: TextureTransform,
    /// Optional linear RGB tints and cutoffs. With these enabled, vertex RGB
    /// encodes neutral shade, region (0 = none, 1..=4) and gradient coordinate.
    pub regions: Option<[[f32; 4]; 4]>,
    /// Optional masks 5..8 followed by their four independent opacities.
    pub layers: Option<[[f32; 4]; 5]>,
    /// Optional source texture filename extracted from OGRE `.material` scripts.
    pub source_texture_uri: Option<String>,
}

impl Default for PbrMaterial {
    fn default() -> Self {
        Self {
            name: "DefaultPbrMaterial".to_string(),
            base_color: [0.8, 0.8, 0.8, 1.0],
            metallic: 0.0,
            roughness: 0.5,
            clearcoat: 0.0,
            clearcoat_roughness: 0.15,
            emissive: [0.0, 0.0, 0.0],
            double_sided: false,
            unlit: false,
            alpha_mode: AlphaMode::Opaque,
            depth_write: true,
            normal_scale: 1.0,
            occlusion_strength: 1.0,
            base_color_texture: None,
            normal_texture: None,
            metallic_roughness_texture: None,
            occlusion_texture: None,
            emissive_texture: None,
            base_color_uv_transform: TextureTransform::default(),
            normal_uv_transform: TextureTransform::default(),
            orm_uv_transform: TextureTransform::default(),
            emissive_uv_transform: TextureTransform::default(),
            regions: None,
            layers: None,
            source_texture_uri: None,
        }
    }
}
