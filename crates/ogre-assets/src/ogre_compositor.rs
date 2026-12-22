use crate::error::AssetError;

/// Parsed classic OGRE `.compositor` post-processing script settings.
#[derive(Debug, Clone, PartialEq)]
pub struct OgreCompositorDef {
    pub name: String,
    pub shadows_enabled: bool,
    pub tone_mapping_enabled: bool,
    pub exposure: f32,
    pub bloom_intensity: f32,
    pub fxaa_enabled: bool,
    pub ibl_intensity: f32,
    /// `0 = Studio`, `1 = Sunset`, `2 = Night`
    pub environment_preset: u32,
}

impl Default for OgreCompositorDef {
    fn default() -> Self {
        Self {
            name: "DefaultCompositor".to_string(),
            shadows_enabled: true,
            tone_mapping_enabled: true,
            exposure: 1.15,
            bloom_intensity: 0.22,
            fxaa_enabled: true,
            ibl_intensity: 0.35,
            environment_preset: 0,
        }
    }
}

/// Parses classic OGRE `.compositor` script blocks into [`OgreCompositorDef`].
pub fn parse_ogre_compositor_script(source: &str) -> Result<Vec<OgreCompositorDef>, AssetError> {
    let mut defs = Vec::new();
    let mut current: Option<OgreCompositorDef> = None;
    let mut depth: usize = 0;

    for (idx, raw_line) in source.lines().enumerate() {
        let line_no = idx + 1;
        let line = raw_line.split("//").next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("compositor ") {
            let name = rest.trim_end_matches('{').trim().to_string();
            if name.is_empty() {
                return Err(AssetError::OgreMaterialParse {
                    line: line_no,
                    message: "compositor declaration missing name".to_string(),
                });
            }
            current = Some(OgreCompositorDef {
                name,
                ..OgreCompositorDef::default()
            });
            if line.contains('{') {
                depth += 1;
            }
            continue;
        }
        if line == "{" {
            depth += 1;
            continue;
        }
        if line == "}" {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                if let Some(def) = current.take() {
                    defs.push(def);
                }
            }
            continue;
        }

        let opens = line.matches('{').count();
        let closes = line.matches('}').count();
        if let Some(def) = current.as_mut() {
            let cleaned = line.trim_end_matches('{').trim();
            let tokens: Vec<&str> = cleaned.split_whitespace().collect();
            if tokens.len() >= 2 {
                let as_bool = |s: &str| matches!(s, "on" | "true" | "1");
                match tokens[0] {
                    "shadows" => def.shadows_enabled = as_bool(tokens[1]),
                    "tone_mapping" | "aces" => def.tone_mapping_enabled = as_bool(tokens[1]),
                    "fxaa" => def.fxaa_enabled = as_bool(tokens[1]),
                    "exposure" => {
                        if let Ok(v) = tokens[1].parse::<f32>() {
                            def.exposure = v.clamp(0.1, 4.0);
                        }
                    }
                    "bloom" | "bloom_intensity" => {
                        if let Ok(v) = tokens[1].parse::<f32>() {
                            def.bloom_intensity = v.clamp(0.0, 2.0);
                        }
                    }
                    "ibl" | "ibl_intensity" => {
                        if let Ok(v) = tokens[1].parse::<f32>() {
                            def.ibl_intensity = v.clamp(0.0, 2.0);
                        }
                    }
                    "environment" => {
                        def.environment_preset = match tokens[1].to_ascii_lowercase().as_str() {
                            "sunset" | "1" => 1,
                            "night" | "2" => 2,
                            _ => 0,
                        };
                    }
                    _ => {}
                }
            }
        }
        depth = depth.saturating_add(opens).saturating_sub(closes);
        if depth == 0 {
            if let Some(def) = current.take() {
                defs.push(def);
            }
        }
    }

    if defs.is_empty() {
        return Err(AssetError::OgreMaterialParse {
            line: 1,
            message: "no compositor block found".to_string(),
        });
    }
    Ok(defs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ogre_compositor_script() {
        let script = r#"
        compositor CinematicSunset {
            technique {
                shadows on
                tone_mapping on
                fxaa on
                exposure 1.45
                bloom_intensity 0.55
                ibl_intensity 0.5
                environment sunset
            }
        }
        "#;
        let defs = parse_ogre_compositor_script(script).unwrap();
        assert_eq!(defs.len(), 1);
        assert_eq!(defs[0].name, "CinematicSunset");
        assert!((defs[0].exposure - 1.45).abs() < 1e-4);
        assert_eq!(defs[0].environment_preset, 1);
    }
}
