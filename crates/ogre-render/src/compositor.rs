/// Declarative render pass types modeled after Ogre-Next Compositor workspaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompositorPassKind {
    ShadowMap,
    SceneOpaquePbr,
    SceneTransparentPbr,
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

/// Runtime-tunable Compositor post-processing, IBL environment, and shadow settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CompositorConfig {
    pub shadows_enabled: bool,
    pub tone_mapping_enabled: bool,
    pub exposure: f32,
    pub bloom_intensity: f32,
    pub fxaa_enabled: bool,
    pub ibl_intensity: f32,
    pub environment: EnvironmentPreset,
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
        }
    }

    /// Returns the ordered active compositor passes for the current configuration.
    pub fn active_passes(&self) -> Vec<CompositorPassKind> {
        let mut passes = Vec::with_capacity(4);
        if self.shadows_enabled {
            passes.push(CompositorPassKind::ShadowMap);
        }
        passes.push(CompositorPassKind::SceneOpaquePbr);
        passes.push(CompositorPassKind::SceneTransparentPbr);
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
                CompositorPassKind::PostProcess,
            ]
        );
        cfg.shadows_enabled = false;
        assert_eq!(
            cfg.active_passes(),
            vec![
                CompositorPassKind::SceneOpaquePbr,
                CompositorPassKind::SceneTransparentPbr,
                CompositorPassKind::PostProcess,
            ]
        );
    }
}
