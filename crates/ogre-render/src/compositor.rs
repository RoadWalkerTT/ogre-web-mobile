/// Declarative render pass types modeled after Ogre-Next Compositor workspaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompositorPassKind {
    ShadowMap,
    SceneOpaquePbr,
    Skybox,
    SceneTransparentPbr,
    KawaseBloom,
    PostProcess,
}

/// Procedural HDRI environment lighting presets for IBL reflections.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(u32)]
pub enum EnvironmentPreset {
    #[default]
    Studio = 0,
    Sunset = 1,
    Night = 2,
}

impl EnvironmentPreset {
    pub const fn from_u32(val: u32) -> Self {
        match val {
            1 => Self::Sunset,
            2 => Self::Night,
            _ => Self::Studio,
        }
    }
}

/// Runtime-tunable Compositor post-processing, IBL environment, skybox, MSAA, and shadow settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CompositorConfig {
    pub shadows_enabled: bool,
    pub tone_mapping_enabled: bool,
    pub exposure: f32,
    pub bloom_intensity: f32,
    pub fxaa_enabled: bool,
    pub ibl_intensity: f32,
    pub environment: EnvironmentPreset,
    /// When `true`, renders the Split-Sum HDRI environment map behind scene geometry.
    pub skybox_enabled: bool,
    /// Mip roughness (`0.0..=1.0`) used when sampling the HDRI skybox background.
    pub skybox_roughness: f32,
    /// Requested MSAA sample count (`1` or `4`). Automatically clamped to `1` on WebGL 2 or unsupported adapters.
    pub msaa_samples: u32,
}

impl Default for CompositorConfig {
    fn default() -> Self {
        Self {
            shadows_enabled: true,
            tone_mapping_enabled: true,
            exposure: 1.15,
            bloom_intensity: 0.22,
            fxaa_enabled: true,
            ibl_intensity: 0.35,
            environment: EnvironmentPreset::Studio,
            skybox_enabled: false,
            skybox_roughness: 0.15,
            msaa_samples: 1,
        }
    }
}

impl CompositorConfig {
    /// Converts a parsed classic OGRE `.compositor` script definition into [`CompositorConfig`].
    pub fn from_ogre_def(def: &ogre_assets::OgreCompositorDef) -> Self {
        Self {
            shadows_enabled: def.shadows_enabled,
            tone_mapping_enabled: def.tone_mapping_enabled,
            exposure: def.exposure,
            bloom_intensity: def.bloom_intensity,
            fxaa_enabled: def.fxaa_enabled,
            ibl_intensity: def.ibl_intensity,
            environment: EnvironmentPreset::from_u32(def.environment_preset),
            ..Self::default()
        }
    }

    /// Returns the ordered active compositor passes for the current configuration.
    pub fn active_passes(&self) -> Vec<CompositorPassKind> {
        let mut passes = Vec::with_capacity(6);
        if self.shadows_enabled {
            passes.push(CompositorPassKind::ShadowMap);
        }
        passes.push(CompositorPassKind::SceneOpaquePbr);
        if self.skybox_enabled {
            passes.push(CompositorPassKind::Skybox);
        }
        passes.push(CompositorPassKind::SceneTransparentPbr);
        if self.bloom_intensity > 0.001 {
            passes.push(CompositorPassKind::KawaseBloom);
        }
        passes.push(CompositorPassKind::PostProcess);
        passes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_expected_compositor_pass_order() {
        let mut cfg = CompositorConfig::default();
        assert_eq!(
            cfg.active_passes(),
            vec![
                CompositorPassKind::ShadowMap,
                CompositorPassKind::SceneOpaquePbr,
                CompositorPassKind::SceneTransparentPbr,
                CompositorPassKind::KawaseBloom,
                CompositorPassKind::PostProcess,
            ]
        );
        cfg.shadows_enabled = false;
        cfg.skybox_enabled = true;
        cfg.bloom_intensity = 0.0;
        assert_eq!(
            cfg.active_passes(),
            vec![
                CompositorPassKind::SceneOpaquePbr,
                CompositorPassKind::Skybox,
                CompositorPassKind::SceneTransparentPbr,
                CompositorPassKind::PostProcess,
            ]
        );
    }
}
