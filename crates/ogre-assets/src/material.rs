#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AlphaMode {
    Opaque,
    Mask { cutoff: f32 },
    Blend,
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
    pub alpha_mode: AlphaMode,
    pub depth_write: bool,
    pub normal_scale: f32,
    pub occlusion_strength: f32,
    pub base_color_texture: Option<u32>,
    pub normal_texture: Option<u32>,
    pub metallic_roughness_texture: Option<u32>,
    pub occlusion_texture: Option<u32>,
    pub emissive_texture: Option<u32>,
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
            alpha_mode: AlphaMode::Opaque,
            depth_write: true,
            normal_scale: 1.0,
            occlusion_strength: 1.0,
            base_color_texture: None,
            normal_texture: None,
            metallic_roughness_texture: None,
            occlusion_texture: None,
            emissive_texture: None,
            source_texture_uri: None,
        }
    }
}
