use crate::error::AssetError;
use crate::ogre_lexer::{tokenize_ogre_script, OgreTokenCursor, OgreTokenKind};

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
/// Supports both multi-line and compact single-line `{ ... }` blocks.
pub fn parse_ogre_compositor_script(source: &str) -> Result<Vec<OgreCompositorDef>, AssetError> {
    let tokens = tokenize_ogre_script(source);
    let mut cursor = OgreTokenCursor::new(&tokens);
    let mut defs = Vec::new();
    let mut current: Option<OgreCompositorDef> = None;
    let mut depth: usize = 0;

    while let Some(tok) = cursor.next_token() {
        match &tok.kind {
            OgreTokenKind::OpenBrace => {
                depth += 1;
            }
            OgreTokenKind::CloseBrace => {
                if depth == 0 {
                    return Err(AssetError::OgreMaterialParse {
                        line: tok.line,
                        message: "unexpected closing brace in compositor script".to_string(),
                    });
                }
                depth -= 1;
                if depth == 0 {
                    if let Some(def) = current.take() {
                        defs.push(def);
                    }
                }
            }
            OgreTokenKind::Word(word) => match word.as_str() {
                "compositor" if current.is_none() => {
                    let Some((name, _)) = cursor.next_word() else {
                        return Err(AssetError::OgreMaterialParse {
                            line: tok.line,
                            message: "compositor declaration missing name".to_string(),
                        });
                    };
                    current = Some(OgreCompositorDef {
                        name: name.to_string(),
                        ..OgreCompositorDef::default()
                    });
                }
                "technique" | "target" | "pass" => {
                    if matches!(cursor.peek().map(|t| &t.kind), Some(OgreTokenKind::Word(_))) {
                        let _ = cursor.next_word();
                    }
                }
                key => {
                    let Some(def) = current.as_mut() else {
                        continue;
                    };
                    let as_bool = |s: &str| matches!(s, "on" | "true" | "1");
                    match key {
                        "shadows" => {
                            if let Some((v, _)) = cursor.next_word() {
                                def.shadows_enabled = as_bool(v);
                            }
                        }
                        "tone_mapping" | "aces" => {
                            if let Some((v, _)) = cursor.next_word() {
                                def.tone_mapping_enabled = as_bool(v);
                            }
                        }
                        "fxaa" => {
                            if let Some((v, _)) = cursor.next_word() {
                                def.fxaa_enabled = as_bool(v);
                            }
                        }
                        "exposure" => {
                            if let Some((v, _)) = cursor.next_word() {
                                if let Ok(val) = v.parse::<f32>() {
                                    def.exposure = val.clamp(0.1, 4.0);
                                }
                            }
                        }
                        "bloom" | "bloom_intensity" => {
                            if let Some((v, _)) = cursor.next_word() {
                                if let Ok(val) = v.parse::<f32>() {
                                    def.bloom_intensity = val.clamp(0.0, 2.0);
                                }
                            }
                        }
                        "ibl" | "ibl_intensity" => {
                            if let Some((v, _)) = cursor.next_word() {
                                if let Ok(val) = v.parse::<f32>() {
                                    def.ibl_intensity = val.clamp(0.0, 2.0);
                                }
                            }
                        }
                        "environment" => {
                            if let Some((v, _)) = cursor.next_word() {
                                def.environment_preset = match v.to_ascii_lowercase().as_str() {
                                    "sunset" | "1" => 1,
                                    "night" | "2" => 2,
                                    _ => 0,
                                };
                            }
                        }
                        _ => {}
                    }
                }
            },
        }
    }

    if depth != 0 {
        return Err(AssetError::OgreMaterialParse {
            line: source.lines().count().max(1),
            message: "unclosed brace in compositor script".to_string(),
        });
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

    #[test]
    fn parses_single_line_ogre_compositor_script() {
        let defs = parse_ogre_compositor_script(
            "compositor NightOneLine { technique { shadows off exposure 1.3 bloom_intensity 0.35 environment night } }",
        )
        .unwrap();
        assert_eq!(defs.len(), 1);
        assert_eq!(defs[0].name, "NightOneLine");
        assert!(!defs[0].shadows_enabled);
        assert!((defs[0].exposure - 1.3).abs() < 1e-4);
        assert_eq!(defs[0].environment_preset, 2);
    }
}
