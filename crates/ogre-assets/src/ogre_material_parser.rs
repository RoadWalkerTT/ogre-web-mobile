use crate::error::AssetError;
use crate::material::{AlphaMode, PbrMaterial};
use crate::ogre_lexer::{tokenize_ogre_script, OgreTokenCursor, OgreTokenKind};

/// Parses classic OGRE `.material` scripts (`material -> technique -> pass -> texture_unit`)
/// and translates Blinn-Phong properties, blend modes, Clearcoat, and texture references into [`PbrMaterial`].
/// Supports both classic multi-line and compact single-line `{ ... }` blocks.
pub fn parse_ogre_material_script(source: &str) -> Result<Vec<PbrMaterial>, AssetError> {
    let tokens = tokenize_ogre_script(source);
    let mut cursor = OgreTokenCursor::new(&tokens);
    let mut materials = Vec::new();
    let mut current: Option<PbrMaterial> = None;
    let mut brace_depth: usize = 0;

    while let Some(tok) = cursor.next_token() {
        match &tok.kind {
            OgreTokenKind::OpenBrace => {
                brace_depth += 1;
            }
            OgreTokenKind::CloseBrace => {
                if brace_depth == 0 {
                    return Err(AssetError::OgreMaterialParse {
                        line: tok.line,
                        message: "unexpected closing brace".to_string(),
                    });
                }
                brace_depth -= 1;
                if brace_depth == 0 {
                    if let Some(mat) = current.take() {
                        materials.push(mat);
                    }
                }
            }
            OgreTokenKind::Word(word) => match word.as_str() {
                "material" => {
                    if current.is_some() {
                        return Err(AssetError::OgreMaterialParse {
                            line: tok.line,
                            message: "nested material block is not allowed".to_string(),
                        });
                    }
                    let Some((name, _)) = cursor.next_word() else {
                        return Err(AssetError::OgreMaterialParse {
                            line: tok.line,
                            message: "material declaration missing name".to_string(),
                        });
                    };
                    current = Some(PbrMaterial {
                        name: name.to_string(),
                        ..PbrMaterial::default()
                    });
                }
                "technique" | "pass" | "texture_unit" => {
                    if matches!(cursor.peek().map(|t| &t.kind), Some(OgreTokenKind::Word(_))) {
                        let _ = cursor.next_word();
                    }
                }
                key => {
                    let Some(mat) = current.as_mut() else {
                        continue;
                    };
                    match key {
                        "diffuse" => {
                            let nums = cursor.take_f32s(4);
                            if nums.len() < 3 {
                                return Err(AssetError::OgreMaterialParse {
                                    line: tok.line,
                                    message:
                                        "diffuse directive requires at least 3 numeric channels"
                                            .to_string(),
                                });
                            }
                            mat.base_color =
                                [nums[0], nums[1], nums[2], *nums.get(3).unwrap_or(&1.0)];
                        }
                        "emissive" => {
                            let nums = cursor.take_f32s(4);
                            if nums.len() < 3 {
                                return Err(AssetError::OgreMaterialParse {
                                    line: tok.line,
                                    message:
                                        "emissive directive requires at least 3 numeric channels"
                                            .to_string(),
                                });
                            }
                            mat.emissive = [nums[0], nums[1], nums[2]];
                        }
                        "specular" => {
                            let nums = cursor.take_f32s(5);
                            if let Some(&shininess) = nums.last() {
                                let clamped = shininess.clamp(1.0, 256.0);
                                mat.roughness = (2.0 / (clamped + 2.0)).sqrt().clamp(0.05, 1.0);
                            }
                            if nums.len() >= 3 {
                                let spec_luma = (nums[0] + nums[1] + nums[2]) / 3.0;
                                mat.metallic = (spec_luma * 0.5).clamp(0.0, 1.0);
                            }
                        }
                        "cull_hardware" => {
                            if let Some((mode, _)) = cursor.next_word() {
                                if mode == "none" {
                                    mat.double_sided = true;
                                }
                            }
                        }
                        "clearcoat" => {
                            let nums = cursor.take_f32s(2);
                            if let Some(&factor) = nums.first() {
                                mat.clearcoat = factor.clamp(0.0, 1.0);
                            }
                            if let Some(&rough) = nums.get(1) {
                                mat.clearcoat_roughness = rough.clamp(0.04, 1.0);
                            }
                        }
                        "depth_write" => {
                            if let Some((mode, _)) = cursor.next_word() {
                                if mode == "off" {
                                    mat.depth_write = false;
                                }
                            }
                        }
                        "scene_blend" => {
                            if let Some((mode, _)) = cursor.next_word() {
                                if matches!(mode, "alpha_blend" | "add") {
                                    mat.alpha_mode = AlphaMode::Blend;
                                    mat.depth_write = false;
                                }
                            }
                        }
                        "alpha_rejection" => {
                            let _ = cursor.next_word(); // comparison op e.g. greater_equal
                            if let Some((val_str, _)) = cursor.next_word() {
                                if let Ok(raw_cutoff) = val_str.parse::<f32>() {
                                    let cutoff = if raw_cutoff > 1.0 {
                                        (raw_cutoff / 255.0).clamp(0.0, 1.0)
                                    } else {
                                        raw_cutoff.clamp(0.0, 1.0)
                                    };
                                    mat.alpha_mode = AlphaMode::Mask { cutoff };
                                }
                            }
                        }
                        "texture" => {
                            if let Some((uri, _)) = cursor.next_word() {
                                mat.source_texture_uri = Some(uri.to_string());
                            }
                        }
                        _ => {}
                    }
                }
            },
        }
    }

    if brace_depth != 0 {
        return Err(AssetError::OgreMaterialParse {
            line: source.lines().count().max(1),
            message: "unclosed brace in material script".to_string(),
        });
    }

    Ok(materials)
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

    #[test]
    fn parses_single_line_ogre_material_with_clearcoat() {
        let mats = parse_ogre_material_script(
            "material Inline/CarPaint { technique { pass { diffuse 0.9 0.1 0.1 1.0 clearcoat 0.95 0.08 texture_unit { texture paint.png } } } }",
        )
        .unwrap();
        assert_eq!(mats.len(), 1);
        assert_eq!(mats[0].name, "Inline/CarPaint");
        assert!((mats[0].clearcoat - 0.95).abs() < 1e-4);
        assert_eq!(mats[0].source_texture_uri.as_deref(), Some("paint.png"));
    }
}
