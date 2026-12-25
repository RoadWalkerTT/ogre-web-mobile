use crate::error::AssetError;
use crate::mesh::{MeshData, Vertex};

#[derive(Debug, Clone, PartialEq)]
pub struct DotSceneEntity {
    pub name: String,
    pub mesh_file: String,
    pub material_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DotSceneNode {
    pub name: String,
    pub parent: Option<usize>,
    pub position: [f32; 3],
    pub rotation: [f32; 4],
    pub scale: [f32; 3],
    pub entities: Vec<DotSceneEntity>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct DotScene {
    pub nodes: Vec<DotSceneNode>,
}

/// Parses classic OGRE `.mesh.xml` submesh geometry into engine-neutral [`MeshData`].
pub fn parse_ogre_mesh_xml(xml: &str) -> Result<Vec<MeshData>, AssetError> {
    let mut meshes = Vec::new();
    let mut submesh_index = 0usize;
    let mut in_submesh = false;
    let mut current_name = String::new();
    let mut vertices: Vec<Vertex> = Vec::new();
    let mut indices: Vec<u32> = Vec::new();
    let mut pending_pos: Option<[f32; 3]> = None;
    let mut pending_norm: [f32; 3] = [0.0, 1.0, 0.0];
    let mut pending_uv: [f32; 2] = [0.0, 0.0];

    for token in iterate_xml_tags(xml) {
        let trimmed = token.trim();
        if trimmed.starts_with("submesh ") || trimmed == "submesh" {
            in_submesh = true;
            current_name = extract_attr(trimmed, "material")
                .unwrap_or_else(|| format!("OgreSubmesh_{submesh_index}"));
            vertices.clear();
            indices.clear();
            submesh_index += 1;
        } else if trimmed == "/submesh" && in_submesh {
            meshes.push(MeshData {
                name: current_name.clone(),
                vertices: std::mem::take(&mut vertices),
                indices: std::mem::take(&mut indices),
                morph_targets: Vec::new(),
                tangents: Vec::new(),
            });
            in_submesh = false;
        } else if in_submesh && trimmed.starts_with("face ") {
            let v1 = parse_attr_u32(trimmed, "v1")?;
            let v2 = parse_attr_u32(trimmed, "v2")?;
            let v3 = parse_attr_u32(trimmed, "v3")?;
            indices.extend_from_slice(&[v1, v2, v3]);
        } else if in_submesh && (trimmed == "vertex" || trimmed.starts_with("vertex ")) {
            pending_pos = None;
            pending_norm = [0.0, 1.0, 0.0];
            pending_uv = [0.0, 0.0];
        } else if in_submesh && trimmed.starts_with("position ") {
            pending_pos = Some([
                parse_attr_f32(trimmed, "x")?,
                parse_attr_f32(trimmed, "y")?,
                parse_attr_f32(trimmed, "z")?,
            ]);
        } else if in_submesh && trimmed.starts_with("normal ") {
            pending_norm = [
                parse_attr_f32(trimmed, "x")?,
                parse_attr_f32(trimmed, "y")?,
                parse_attr_f32(trimmed, "z")?,
            ];
        } else if in_submesh && trimmed.starts_with("texcoord ") {
            pending_uv = [parse_attr_f32(trimmed, "u")?, parse_attr_f32(trimmed, "v")?];
        } else if in_submesh && trimmed == "/vertex" {
            if let Some(position) = pending_pos.take() {
                vertices.push(Vertex::new(position, pending_norm, pending_uv));
            }
        }
    }

    if meshes.is_empty() {
        return Err(AssetError::OgreXmlParse(
            "no <submesh> elements found in .mesh.xml".to_string(),
        ));
    }

    Ok(meshes)
}

/// Parses classic OGRE DotScene (`.scene`) XML hierarchy into [`DotScene`].
pub fn parse_ogre_dotscene(xml: &str) -> Result<DotScene, AssetError> {
    let mut nodes: Vec<DotSceneNode> = Vec::new();
    let mut node_stack: Vec<usize> = Vec::new();

    for token in iterate_xml_tags(xml) {
        let trimmed = token.trim();
        let self_closing = trimmed.ends_with('/');

        if trimmed.starts_with("node ") || trimmed == "node" {
            let name = extract_attr(trimmed, "name")
                .unwrap_or_else(|| format!("DotSceneNode_{}", nodes.len()));
            let parent = node_stack.last().copied();
            let idx = nodes.len();
            nodes.push(DotSceneNode {
                name,
                parent,
                position: [0.0, 0.0, 0.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
                scale: [1.0, 1.0, 1.0],
                entities: Vec::new(),
            });
            if !self_closing {
                node_stack.push(idx);
            }
        } else if trimmed == "/node" {
            node_stack.pop();
        } else if let Some(&curr_idx) = node_stack.last() {
            if trimmed.starts_with("position ") {
                nodes[curr_idx].position = [
                    parse_attr_f32(trimmed, "x")?,
                    parse_attr_f32(trimmed, "y")?,
                    parse_attr_f32(trimmed, "z")?,
                ];
            } else if trimmed.starts_with("rotation ") {
                let qx = extract_attr(trimmed, "qx")
                    .and_then(|v| v.parse::<f32>().ok())
                    .unwrap_or(0.0);
                let qy = extract_attr(trimmed, "qy")
                    .and_then(|v| v.parse::<f32>().ok())
                    .unwrap_or(0.0);
                let qz = extract_attr(trimmed, "qz")
                    .and_then(|v| v.parse::<f32>().ok())
                    .unwrap_or(0.0);
                let qw = extract_attr(trimmed, "qw")
                    .and_then(|v| v.parse::<f32>().ok())
                    .unwrap_or(1.0);
                nodes[curr_idx].rotation = [qx, qy, qz, qw];
            } else if trimmed.starts_with("scale ") {
                nodes[curr_idx].scale = [
                    parse_attr_f32(trimmed, "x")?,
                    parse_attr_f32(trimmed, "y")?,
                    parse_attr_f32(trimmed, "z")?,
                ];
            } else if trimmed.starts_with("entity ") {
                let name = extract_attr(trimmed, "name").unwrap_or_else(|| "Entity".to_string());
                let mesh_file =
                    extract_attr(trimmed, "meshFile").unwrap_or_else(|| "cube.mesh".to_string());
                let material_name = extract_attr(trimmed, "materialName");
                nodes[curr_idx].entities.push(DotSceneEntity {
                    name,
                    mesh_file,
                    material_name,
                });
            }
        }
    }

    if nodes.is_empty() {
        return Err(AssetError::OgreXmlParse(
            "no <node> elements found in .scene".to_string(),
        ));
    }

    Ok(DotScene { nodes })
}

fn iterate_xml_tags(xml: &str) -> Vec<&str> {
    let mut tags = Vec::new();
    let bytes = xml.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            if let Some(end_rel) = xml[i + 1..].find('>') {
                let tag = &xml[i + 1..i + 1 + end_rel];
                if !tag.starts_with('?') && !tag.starts_with('!') {
                    tags.push(tag);
                }
                i += end_rel + 2;
                continue;
            }
        }
        i += 1;
    }
    tags
}

fn extract_attr(tag: &str, key: &str) -> Option<String> {
    let needle = format!("{key}=\"");
    let bytes = tag.as_bytes();
    let mut search_from = 0usize;
    while let Some(rel) = tag[search_from..].find(&needle) {
        let pos = search_from + rel;
        let boundary_ok = pos == 0 || bytes[pos - 1].is_ascii_whitespace();
        if boundary_ok {
            let start = pos + needle.len();
            let rest = &tag[start..];
            let end = rest.find('"')?;
            return Some(rest[..end].to_string());
        }
        search_from = pos + 1;
    }
    None
}

fn parse_attr_f32(tag: &str, key: &str) -> Result<f32, AssetError> {
    let raw = extract_attr(tag, key)
        .ok_or_else(|| AssetError::OgreXmlParse(format!("missing float attribute '{key}'")))?;
    raw.parse::<f32>()
        .map_err(|_| AssetError::OgreXmlParse(format!("invalid float '{raw}' for '{key}'")))
}

fn parse_attr_u32(tag: &str, key: &str) -> Result<u32, AssetError> {
    let raw = extract_attr(tag, key)
        .ok_or_else(|| AssetError::OgreXmlParse(format!("missing integer attribute '{key}'")))?;
    raw.parse::<u32>()
        .map_err(|_| AssetError::OgreXmlParse(format!("invalid integer '{raw}' for '{key}'")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ogre_mesh_xml_geometry() {
        let xml = r#"
            <mesh>
              <submeshes>
                <submesh material="Examples/RustySteel">
                  <faces count="1">
                    <face v1="0" v2="1" v3="2" />
                  </faces>
                  <geometry vertexcount="3">
                    <vertexbuffer positions="true" normals="true" texture_coords="1">
                      <vertex>
                        <position x="0" y="1" z="0" />
                        <normal x="0" y="0" z="1" />
                        <texcoord u="0.5" v="0" />
                      </vertex>
                      <vertex>
                        <position x="-1" y="-1" z="0" />
                        <normal x="0" y="0" z="1" />
                        <texcoord u="0" v="1" />
                      </vertex>
                      <vertex>
                        <position x="1" y="-1" z="0" />
                        <normal x="0" y="0" z="1" />
                        <texcoord u="1" v="1" />
                      </vertex>
                    </vertexbuffer>
                  </geometry>
                </submesh>
              </submeshes>
            </mesh>
        "#;

        let meshes = parse_ogre_mesh_xml(xml).unwrap();
        assert_eq!(meshes.len(), 1);
        assert_eq!(meshes[0].name, "Examples/RustySteel");
        assert_eq!(meshes[0].vertices.len(), 3);
        assert_eq!(meshes[0].indices, vec![0, 1, 2]);
    }

    #[test]
    fn parses_ogre_dotscene_hierarchy() {
        let xml = r#"
            <scene formatVersion="1.0">
              <nodes>
                <node name="TowerRoot">
                  <position x="0" y="0" z="0" />
                  <node name="Turret">
                    <position x="0" y="3.5" z="0" />
                    <scale x="1.2" y="1.2" z="1.2" />
                    <entity name="TurretMesh" meshFile="turret.mesh" materialName="Examples/Steel" />
                  </node>
                </node>
              </nodes>
            </scene>
        "#;

        let scene = parse_ogre_dotscene(xml).unwrap();
        assert_eq!(scene.nodes.len(), 2);
        assert_eq!(scene.nodes[0].name, "TowerRoot");
        assert_eq!(scene.nodes[1].parent, Some(0));
        assert_eq!(scene.nodes[1].position, [0.0, 3.5, 0.0]);
        assert_eq!(scene.nodes[1].entities.len(), 1);
        assert_eq!(scene.nodes[1].entities[0].mesh_file, "turret.mesh");
    }

    #[test]
    fn extract_attr_respects_attribute_boundaries() {
        let tag = r#"rotation qx="0.25" qy="0.5" x="1.5" y="2.5""#;
        assert_eq!(extract_attr(tag, "qx").as_deref(), Some("0.25"));
        assert_eq!(extract_attr(tag, "x").as_deref(), Some("1.5"));
        assert_eq!(extract_attr(tag, "y").as_deref(), Some("2.5"));
        assert_eq!(extract_attr(tag, "z"), None);
    }
}
