use crate::error::AssetError;
use crate::material::{AlphaMode, PbrMaterial};

/// Parses classic OGRE `.material` scripts (`material -> technique -> pass -> texture_unit`)
/// and translates Blinn-Phong properties, blend modes, and texture references into [`PbrMaterial`].
pub fn parse_ogre_material_script(source: &str) -> Result<Vec<PbrMaterial>, AssetError> {
    let mut materials = Vec::new();
    let mut current: Option<PbrMaterial> = None;
    let mut brace_depth: usize = 0;

    for (zero_idx, raw_line) in source.lines().enumerate() {
        let line_no = zero_idx + 1;
        let line = raw_line.split("//").next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }

        if let Some(rest) = line.strip_prefix("material ") {
            if current.is_some() {
                return Err(AssetError::OgreMaterialParse {
                    line: line_no,
                    message: "nested material block is not allowed".to_string(),
                });
            }
            let name = rest.trim_end_matches('{').trim().to_string();
            if name.is_empty() {
                return Err(AssetError::OgreMaterialParse {
                    line: line_no,
                    message: "material declaration missing name".to_string(),
                });
            }
            current = Some(PbrMaterial {
                name,
                ..PbrMaterial::default()
            });
            if line.contains('{') {
                brace_depth += 1;
            }
            continue;
        }

        let opens = line.matches('{').count();
        let closes = line.matches('}').count();

        if line == "{" {
            brace_depth += 1;
            continue;
        }

        if line == "}" {
            if brace_depth == 0 {
                return Err(AssetError::OgreMaterialParse {
                    line: line_no,
                    message: "unexpected closing brace".to_string(),
                });
            }
            brace_depth -= 1;
            if brace_depth == 0 {
                if let Some(mat) = current.take() {
                    materials.push(mat);
                }
            }
            continue;
        }

        if let Some(mat) = current.as_mut() {
            let cleaned = line.trim_end_matches('{').trim();
            let tokens: Vec<&str> = cleaned.split_whitespace().collect();
            if !tokens.is_empty() {
                match tokens[0] {
                    "diffuse" => {
                        let color = parse_rgba(&tokens[1..], line_no)?;
                        mat.base_color = color;
                    }
                    "emissive" => {
                        let color = parse_rgba(&tokens[1..], line_no)?;
                        mat.emissive = [color[0], color[1], color[2]];
                    }
                    "specular" => {
                        if let Some(shininess_str) = tokens.last() {
                            if let Ok(shininess) = shininess_str.parse::<f32>() {
                                let clamped = shininess.clamp(1.0, 256.0);
                                mat.roughness = (2.0 / (clamped + 2.0)).sqrt().clamp(0.05, 1.0);
                            }
                        }
                        if tokens.len() >= 4 {
                            if let (Ok(r), Ok(g), Ok(b)) = (
                                tokens[1].parse::<f32>(),
                                tokens[2].parse::<f32>(),
                                tokens[3].parse::<f32>(),
                            ) {
                                let spec_luma = (r + g + b) / 3.0;
                                mat.metallic = (spec_luma * 0.5).clamp(0.0, 1.0);
                            }
                        }
                    }
                    "cull_hardware" if tokens.get(1) == Some(&"none") => {
                        mat.double_sided = true;
                    }
                    "clearcoat" if tokens.len() >= 2 => {
                        if let Ok(factor) = tokens[1].parse::<f32>() {
                            mat.clearcoat = factor.clamp(0.0, 1.0);
                        }
                        if let Some(Ok(r)) = tokens.get(2).map(|s| s.parse::<f32>()) {
                            mat.clearcoat_roughness = r.clamp(0.04, 1.0);
                        }
                    }
                    "depth_write" if tokens.get(1) == Some(&"off") => {
                        mat.depth_write = false;
                    }
                    "scene_blend" if matches!(tokens.get(1), Some(&"alpha_blend" | &"add")) => {
                        mat.alpha_mode = AlphaMode::Blend;
                        mat.depth_write = false;
                    }
                    "alpha_rejection" if tokens.len() >= 3 => {
                        if let Ok(raw_cutoff) = tokens[2].parse::<f32>() {
                            let cutoff = if raw_cutoff > 1.0 {
                                (raw_cutoff / 255.0).clamp(0.0, 1.0)
                            } else {
                                raw_cutoff.clamp(0.0, 1.0)
                            };
                            mat.alpha_mode = AlphaMode::Mask { cutoff };
                        }
                    }
                    "texture" if tokens.len() >= 2 => {
                        mat.source_texture_uri = Some(tokens[1].to_string());
                    }
                    _ => {}
                }
            }
        }

        brace_depth = brace_depth.saturating_add(opens);
        if closes > brace_depth {
            return Err(AssetError::OgreMaterialParse {
                line: line_no,
                message: "unexpected closing brace".to_string(),
            });
        }
        brace_depth -= closes;
        if brace_depth == 0 {
            if let Some(mat) = current.take() {
                materials.push(mat);
            }
        }
    }

    if brace_depth != 0 {
        return Err(AssetError::OgreMaterialParse {
            line: source.lines().count(),
            message: "unclosed brace in material script".to_string(),
        });
    }

    Ok(materials)
}

fn parse_rgba(tokens: &[&str], line: usize) -> Result<[f32; 4], AssetError> {
    if tokens.len() < 3 {
        return Err(AssetError::OgreMaterialParse {
            line,
            message: "color directive requires at least 3 numeric channels".to_string(),
        });
    }
    let parse_channel = |raw: &str| {
        raw.parse::<f32>()
            .map_err(|_| AssetError::OgreMaterialParse {
                line,
                message: format!("invalid float channel '{raw}'"),
            })
    };
    let r = parse_channel(tokens[0])?;
    let g = parse_channel(tokens[1])?;
    let b = parse_channel(tokens[2])?;
    let a = if tokens.len() >= 4 {
        parse_channel(tokens[3])?
    } else {
        1.0
    };
    Ok([r, g, b, a])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_classic_ogre_material_with_texture_unit_and_blend() {
        let script = r#"
            material Examples/RustySteel
            {
                technique
                {
                    pass
                    {
                        diffuse 0.8 0.4 0.2 1.0
                        specular 0.9 0.9 0.9 64.0
                        emissive 0.1 0.0 0.0
                        cull_hardware none
                        alpha_rejection greater_equal 128
                        texture_unit
                        {
                            texture rusty_steel_albedo.png
                        }
                    }
                }
            }
        "#;

        let mats = parse_ogre_material_script(script).unwrap();
        assert_eq!(mats.len(), 1);
        assert_eq!(mats[0].name, "Examples/RustySteel");
        assert_eq!(mats[0].base_color, [0.8, 0.4, 0.2, 1.0]);
        assert_eq!(mats[0].emissive, [0.1, 0.0, 0.0]);
        assert!(mats[0].double_sided);
        assert!(mats[0].roughness < 0.25);
        assert_eq!(
            mats[0].source_texture_uri.as_deref(),
            Some("rusty_steel_albedo.png")
        );
        assert!(
            matches!(mats[0].alpha_mode, AlphaMode::Mask { cutoff } if (cutoff - 128.0 / 255.0).abs() < 1e-3)
        );
    }
}
