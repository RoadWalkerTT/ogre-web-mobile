use crate::error::AssetError;
use crate::material::{AlphaMode, PbrMaterial};
use crate::mesh::{MeshData, Vertex};
use crate::skeleton::{
    AnimationChannel, AnimationClip, InterpolationMode, Joint, Keyframe, Skeleton,
};
use glam::{Mat4, Quat, Vec3};
use std::collections::{HashMap, HashSet};

const MAX_GLTF_VERTICES: usize = 2_000_000;
const MAX_GLTF_INDICES: usize = 6_000_000;
const MAX_GLTF_EMBEDDED_IMAGE_BYTES: usize = 128 * 1024 * 1024;

/// Scene graph node definition extracted from glTF 2.0 for direct mapping to OGRE `SceneNode`.
#[derive(Debug, Clone)]
pub struct SceneNodeDef {
    pub name: String,
    pub parent: Option<usize>,
    pub translation: [f32; 3],
    pub rotation: [f32; 4],
    pub scale: [f32; 3],
    pub mesh_indices: Vec<usize>,
    pub material_indices: Vec<usize>,
    pub skin_index: Option<usize>,
}

/// Raw embedded image bytes extracted from a `.glb` / data-URI `.gltf` asset
/// (ready for Web `createImageBitmap` or native image decoding without WASM decoder bloat).
#[derive(Debug, Clone)]
pub struct EmbeddedImage {
    pub name: String,
    pub mime_type: String,
    pub srgb: bool,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct LoadedSceneAsset {
    pub meshes: Vec<MeshData>,
    pub materials: Vec<PbrMaterial>,
    /// Scene nodes ordered strictly parent-first for the selected scene (`parent < index`).
    pub nodes: Vec<SceneNodeDef>,
    pub skeletons: Vec<Skeleton>,
    /// Per-skeleton animation clips aligned 1-to-1 with `skeletons` so multi-skin assets
    /// never collide on local joint indices or animate unrelated skeletons.
    pub skin_animations: Vec<Vec<AnimationClip>>,
    /// Flattened animation clips retained for convenience/backwards compatibility.
    pub animations: Vec<AnimationClip>,
    pub images: Vec<EmbeddedImage>,
}

/// Decodes a binary `.glb` or embedded `.gltf` byte slice into meshes, PBR materials,
/// hierarchical scene nodes, skeletons, and animations without pulling in software image decoders.
pub fn load_gltf_from_slice(bytes: &[u8]) -> Result<LoadedSceneAsset, AssetError> {
    let gltf =
        gltf::Gltf::from_slice(bytes).map_err(|err| AssetError::GltfDecode(err.to_string()))?;

    let mut buffer_storage: Vec<Vec<u8>> = Vec::new();
    for buffer in gltf.buffers() {
        match buffer.source() {
            gltf::buffer::Source::Bin => {
                let blob = gltf.blob.as_ref().ok_or_else(|| {
                    AssetError::GltfDecode("missing GLB binary chunk".to_string())
                })?;
                buffer_storage.push(blob.clone());
            }
            gltf::buffer::Source::Uri(uri) => {
                if let Some(decoded) = decode_data_uri_base64(uri) {
                    buffer_storage.push(decoded);
                } else {
                    return Err(AssetError::GltfDecode(format!(
                        "external buffer URI '{uri}' is not supported in slice loader; pack as .glb"
                    )));
                }
            }
        }
    }

    let mut srgb_image_indices = std::collections::HashSet::new();
    let mut linear_image_indices = std::collections::HashSet::new();
    let mut materials = Vec::new();
    for mat in gltf.materials() {
        let pbr = mat.pbr_metallic_roughness();
        let alpha_mode = match mat.alpha_mode() {
            gltf::material::AlphaMode::Opaque => AlphaMode::Opaque,
            gltf::material::AlphaMode::Mask => AlphaMode::Mask {
                cutoff: mat.alpha_cutoff().unwrap_or(0.5),
            },
            gltf::material::AlphaMode::Blend => AlphaMode::Blend,
        };
        let (clearcoat, clearcoat_roughness) = mat
            .extension_value("KHR_materials_clearcoat")
            .map(|ext| {
                let factor = ext
                    .get("clearcoatFactor")
                    .and_then(|v| v.as_f64())
                    .map(|v| (v as f32).clamp(0.0, 1.0))
                    .unwrap_or(0.0);
                let rough = ext
                    .get("clearcoatRoughnessFactor")
                    .and_then(|v| v.as_f64())
                    .map(|v| (v as f32).clamp(0.04, 1.0))
                    .unwrap_or(0.15);
                (factor, rough)
            })
            .unwrap_or((0.0, 0.15));

        let base_color_texture = pbr.base_color_texture().map(|t| {
            let idx = t.texture().source().index();
            srgb_image_indices.insert(idx);
            idx as u32
        });
        let normal_texture = mat.normal_texture().map(|t| {
            let idx = t.texture().source().index();
            linear_image_indices.insert(idx);
            idx as u32
        });
        let metallic_roughness_texture = pbr.metallic_roughness_texture().map(|t| {
            let idx = t.texture().source().index();
            linear_image_indices.insert(idx);
            idx as u32
        });
        let occlusion_texture = mat.occlusion_texture().map(|t| {
            let idx = t.texture().source().index();
            linear_image_indices.insert(idx);
            idx as u32
        });
        let emissive_texture = mat.emissive_texture().map(|t| {
            let idx = t.texture().source().index();
            srgb_image_indices.insert(idx);
            idx as u32
        });

        materials.push(PbrMaterial {
            name: mat.name().unwrap_or("UnnamedGltfMaterial").to_string(),
            base_color: pbr.base_color_factor(),
            metallic: pbr.metallic_factor(),
            roughness: pbr.roughness_factor(),
            clearcoat,
            clearcoat_roughness,
            emissive: mat.emissive_factor(),
            double_sided: mat.double_sided(),
            alpha_mode,
            depth_write: !matches!(alpha_mode, AlphaMode::Blend),
            normal_scale: mat.normal_texture().map(|n| n.scale()).unwrap_or(1.0),
            occlusion_strength: mat.occlusion_texture().map(|o| o.strength()).unwrap_or(1.0),
            base_color_texture,
            normal_texture,
            metallic_roughness_texture,
            occlusion_texture,
            emissive_texture,
            source_texture_uri: None,
        });
    }

    let mut default_material_idx: Option<usize> = None;
    let mut meshes = Vec::new();
    let mut mesh_primitive_ranges: HashMap<usize, Vec<(usize, usize)>> = HashMap::new();
    let mut total_vertices = 0usize;
    let mut total_indices = 0usize;

    for mesh in gltf.meshes() {
        let mesh_name = mesh.name().unwrap_or("UnnamedGltfMesh").to_string();
        let mut prim_entries = Vec::new();
        for (prim_idx, primitive) in mesh.primitives().enumerate() {
            let mode = primitive.mode();
            if !matches!(
                mode,
                gltf::mesh::Mode::Triangles
                    | gltf::mesh::Mode::TriangleStrip
                    | gltf::mesh::Mode::TriangleFan
            ) {
                return Err(AssetError::GltfDecode(format!(
                    "unsupported glTF primitive mode {mode:?} on mesh '{mesh_name}' primitive {prim_idx}; only Triangles, TriangleStrip, and TriangleFan are supported"
                )));
            }

            let reader =
                primitive.reader(|buffer| buffer_storage.get(buffer.index()).map(Vec::as_slice));
            let Some(positions) = reader.read_positions() else {
                continue;
            };
            let pos_vec: Vec<[f32; 3]> = positions.collect();
            total_vertices = total_vertices.checked_add(pos_vec.len()).ok_or_else(|| {
                AssetError::GltfDecode("glTF cumulative vertex count overflow".to_string())
            })?;
            if total_vertices > MAX_GLTF_VERTICES {
                return Err(AssetError::GltfDecode(format!(
                    "glTF vertex count ({total_vertices}) exceeds import budget ({MAX_GLTF_VERTICES})"
                )));
            }

            let norm_vec: Vec<[f32; 3]> = reader
                .read_normals()
                .map(|iter| iter.collect())
                .unwrap_or_else(|| vec![[0.0, 1.0, 0.0]; pos_vec.len()]);
            let uv_vec: Vec<[f32; 2]> = reader
                .read_tex_coords(0)
                .map(|coords| coords.into_f32().collect())
                .unwrap_or_else(|| vec![[0.0, 0.0]; pos_vec.len()]);
            let joints_vec: Vec<[u16; 4]> = reader
                .read_joints(0)
                .map(|j| j.into_u16().collect())
                .unwrap_or_else(|| vec![[0; 4]; pos_vec.len()]);
            let weights_vec: Vec<[f32; 4]> = reader
                .read_weights(0)
                .map(|w| {
                    w.into_f32()
                        .map(|mut arr| {
                            let sum = arr[0] + arr[1] + arr[2] + arr[3];
                            if sum > 1e-6 {
                                arr[0] /= sum;
                                arr[1] /= sum;
                                arr[2] /= sum;
                                arr[3] /= sum;
                            }
                            arr
                        })
                        .collect()
                })
                .unwrap_or_else(|| vec![[0.0; 4]; pos_vec.len()]);

            let vertices: Vec<Vertex> = pos_vec
                .into_iter()
                .enumerate()
                .map(|(i, position)| Vertex {
                    position,
                    normal: norm_vec.get(i).copied().unwrap_or([0.0, 1.0, 0.0]),
                    uv: uv_vec.get(i).copied().unwrap_or([0.0, 0.0]),
                    joints: joints_vec.get(i).copied().unwrap_or([0; 4]),
                    weights: weights_vec.get(i).copied().unwrap_or([0.0; 4]),
                })
                .collect();

            let raw_indices: Vec<u32> = reader
                .read_indices()
                .map(|idx| idx.into_u32().collect())
                .unwrap_or_else(|| (0..vertices.len() as u32).collect());
            for &idx in &raw_indices {
                if idx as usize >= vertices.len() {
                    return Err(AssetError::GltfDecode(format!(
                        "glTF primitive index {idx} out of bounds for vertex count {}",
                        vertices.len()
                    )));
                }
            }

            let indices = match mode {
                gltf::mesh::Mode::Triangles => raw_indices,
                gltf::mesh::Mode::TriangleStrip => expand_triangle_strip(&raw_indices),
                gltf::mesh::Mode::TriangleFan => expand_triangle_fan(&raw_indices),
                _ => unreachable!(),
            };
            total_indices = total_indices.checked_add(indices.len()).ok_or_else(|| {
                AssetError::GltfDecode("glTF cumulative index count overflow".to_string())
            })?;
            if total_indices > MAX_GLTF_INDICES {
                return Err(AssetError::GltfDecode(format!(
                    "glTF index count ({total_indices}) exceeds import budget ({MAX_GLTF_INDICES})"
                )));
            }

            let mut morph_targets = Vec::new();
            for (mt_idx, (pos_iter, norm_iter, _tan_iter)) in
                reader.read_morph_targets().enumerate()
            {
                let position_deltas: Vec<[f32; 3]> = pos_iter
                    .map(|it| it.collect())
                    .unwrap_or_else(|| vec![[0.0; 3]; vertices.len()]);
                let normal_deltas: Vec<[f32; 3]> = norm_iter
                    .map(|it| it.collect())
                    .unwrap_or_else(|| vec![[0.0; 3]; vertices.len()]);
                morph_targets.push(crate::mesh::MorphTarget {
                    name: format!("Morph_{mt_idx}"),
                    position_deltas,
                    normal_deltas,
                });
            }

            let flat_mesh_idx = meshes.len();
            // Assign an independent default material for untextured/unassigned primitives so
            // they never hijack explicit material index 0.
            let mat_idx = match primitive.material().index() {
                Some(idx) => {
                    if idx >= materials.len() {
                        return Err(AssetError::GltfDecode(format!(
                            "glTF primitive references invalid material index {idx}"
                        )));
                    }
                    idx
                }
                None => *default_material_idx.get_or_insert_with(|| {
                    let idx = materials.len();
                    materials.push(PbrMaterial {
                        name: "DefaultGltfMaterial".to_string(),
                        base_color: [1.0, 1.0, 1.0, 1.0],
                        metallic: 1.0,
                        roughness: 1.0,
                        ..PbrMaterial::default()
                    });
                    idx
                }),
            };
            meshes.push(MeshData {
                name: format!("{mesh_name}_{prim_idx}"),
                vertices,
                indices,
                morph_targets,
            });
            prim_entries.push((flat_mesh_idx, mat_idx));
        }
        mesh_primitive_ranges.insert(mesh.index(), prim_entries);
    }

    // Validate glTF node graph (unique single parent per node, acyclic) and build lookups.
    let all_nodes: Vec<gltf::Node<'_>> = gltf.nodes().collect();
    let mut children_map: Vec<Vec<usize>> = vec![Vec::new(); all_nodes.len()];
    let mut parent_map: HashMap<usize, usize> = HashMap::new();
    for node in &all_nodes {
        let p_idx = node.index();
        for child in node.children() {
            let c_idx = child.index();
            if c_idx >= all_nodes.len() {
                return Err(AssetError::GltfDecode(format!(
                    "glTF node {p_idx} references out-of-range child node {c_idx}"
                )));
            }
            if parent_map.insert(c_idx, p_idx).is_some() {
                return Err(AssetError::GltfDecode(format!(
                    "glTF node {c_idx} has multiple parents"
                )));
            }
            children_map[p_idx].push(c_idx);
        }
    }
    detect_node_cycles(&children_map)?;

    // Follow the selected scene (`default_scene` or first scene) rather than silently instantiating
    // nodes from unused scenes; fall back to root nodes only when the file declares no scenes.
    let selected_roots: Vec<usize> =
        if let Some(scene) = gltf.default_scene().or_else(|| gltf.scenes().next()) {
            let mut roots = Vec::new();
            for root_node in scene.nodes() {
                let r_idx = root_node.index();
                if r_idx >= all_nodes.len() {
                    return Err(AssetError::GltfDecode(format!(
                        "glTF scene references out-of-range root node {r_idx}"
                    )));
                }
                if parent_map.contains_key(&r_idx) {
                    return Err(AssetError::GltfDecode(format!(
                        "glTF scene root node {r_idx} is also a child of another node"
                    )));
                }
                roots.push(r_idx);
            }
            roots
        } else {
            (0..all_nodes.len())
                .filter(|idx| !parent_map.contains_key(idx))
                .collect()
        };

    // Emit nodes in strict parent-first pre-order so child-before-parent glTF node arrays always
    // preserve full parent-child transform hierarchy (`parent_out_idx < child_out_idx`).
    let mut nodes = Vec::new();
    let mut visited_nodes = HashSet::new();
    for root_idx in selected_roots {
        emit_node_subtree(
            root_idx,
            None,
            &all_nodes,
            &children_map,
            &mesh_primitive_ranges,
            &mut visited_nodes,
            &mut nodes,
        );
    }

    // Extract skins -> Skeletons with isolated per-skin node->local-joint maps.
    let mut skeletons = Vec::new();
    let mut skin_joint_maps: Vec<HashMap<usize, usize>> = Vec::new();
    for skin in gltf.skins() {
        let reader = skin.reader(|buffer| buffer_storage.get(buffer.index()).map(Vec::as_slice));
        let inv_binds: Vec<Mat4> = reader
            .read_inverse_bind_matrices()
            .map(|iter| iter.map(|m| Mat4::from_cols_array_2d(&m)).collect())
            .unwrap_or_default();

        let joint_nodes: Vec<gltf::Node<'_>> = skin.joints().collect();
        let mut local_map: HashMap<usize, usize> = HashMap::new();
        for (j_idx, j_node) in joint_nodes.iter().enumerate() {
            local_map.insert(j_node.index(), j_idx);
        }

        let joints: Vec<Joint> = joint_nodes
            .iter()
            .enumerate()
            .map(|(j_idx, j_node)| {
                let (t, r, s) = j_node.transform().decomposed();
                let parent_joint = parent_map
                    .get(&j_node.index())
                    .and_then(|p_node_idx| local_map.get(p_node_idx).copied());
                Joint {
                    name: j_node
                        .name()
                        .map(ToString::to_string)
                        .unwrap_or_else(|| format!("Joint_{j_idx}")),
                    parent: parent_joint,
                    inverse_bind_matrix: inv_binds.get(j_idx).copied().unwrap_or(Mat4::IDENTITY),
                    rest_translation: Vec3::from_array(t),
                    rest_rotation: Quat::from_array(r),
                    rest_scale: Vec3::from_array(s),
                }
            })
            .collect();

        skeletons.push(Skeleton {
            name: skin.name().unwrap_or("Skin").to_string(),
            joints,
        });
        skin_joint_maps.push(local_map);
    }

    // Extract animation clips isolated per skin so multi-skeleton scenes never cross-talk on
    // local joint indices; explicitly reject unsupported interpolation and non-skin channels.
    let mut skin_animations: Vec<Vec<AnimationClip>> = vec![Vec::new(); skeletons.len()];
    let mut animations = Vec::new();
    for anim in gltf.animations() {
        let anim_name = anim.name().unwrap_or("Animation").to_string();
        let mut per_skin_channels: Vec<HashMap<usize, AnimationChannel>> =
            vec![HashMap::new(); skeletons.len()];
        let mut per_skin_duration: Vec<f32> = vec![0.0; skeletons.len()];

        for channel in anim.channels() {
            let interp = match channel.sampler().interpolation() {
                gltf::animation::Interpolation::Linear => InterpolationMode::Linear,
                gltf::animation::Interpolation::Step => InterpolationMode::Step,
                gltf::animation::Interpolation::CubicSpline => {
                    return Err(AssetError::GltfDecode(format!(
                        "unsupported glTF CUBICSPLINE animation interpolation in '{anim_name}'"
                    )));
                }
            };

            let target_node_idx = channel.target().node().index();
            let matching_skins: Vec<(usize, usize)> = skin_joint_maps
                .iter()
                .enumerate()
                .filter_map(|(skin_idx, jmap)| {
                    jmap.get(&target_node_idx)
                        .copied()
                        .map(|joint_idx| (skin_idx, joint_idx))
                })
                .collect();
            if matching_skins.is_empty() {
                return Err(AssetError::GltfDecode(format!(
                    "glTF animation '{anim_name}' targets non-joint node {target_node_idx}; non-skeletal node animations are not supported"
                )));
            }

            let reader =
                channel.reader(|buffer| buffer_storage.get(buffer.index()).map(Vec::as_slice));
            let Some(inputs) = reader.read_inputs() else {
                continue;
            };
            let times: Vec<f32> = inputs.collect();
            let last_t = times.last().copied().unwrap_or(0.0);
            let Some(outputs) = reader.read_outputs() else {
                continue;
            };

            match outputs {
                gltf::animation::util::ReadOutputs::Translations(iter) => {
                    let vals: Vec<[f32; 3]> = iter.collect();
                    for &(skin_idx, joint_idx) in &matching_skins {
                        per_skin_duration[skin_idx] = per_skin_duration[skin_idx].max(last_t);
                        let entry =
                            per_skin_channels[skin_idx]
                                .entry(joint_idx)
                                .or_insert_with(|| AnimationChannel {
                                    joint_index: joint_idx,
                                    ..AnimationChannel::default()
                                });
                        entry.translation_interpolation = interp;
                        for (&time_sec, &v) in times.iter().zip(vals.iter()) {
                            entry.translations.push(Keyframe {
                                time_sec,
                                value: Vec3::from_array(v),
                            });
                        }
                    }
                }
                gltf::animation::util::ReadOutputs::Rotations(rot) => {
                    let vals: Vec<[f32; 4]> = rot.into_f32().collect();
                    for &(skin_idx, joint_idx) in &matching_skins {
                        per_skin_duration[skin_idx] = per_skin_duration[skin_idx].max(last_t);
                        let entry =
                            per_skin_channels[skin_idx]
                                .entry(joint_idx)
                                .or_insert_with(|| AnimationChannel {
                                    joint_index: joint_idx,
                                    ..AnimationChannel::default()
                                });
                        entry.rotation_interpolation = interp;
                        for (&time_sec, &q) in times.iter().zip(vals.iter()) {
                            entry.rotations.push(Keyframe {
                                time_sec,
                                value: Quat::from_array(q),
                            });
                        }
                    }
                }
                gltf::animation::util::ReadOutputs::Scales(iter) => {
                    let vals: Vec<[f32; 3]> = iter.collect();
                    for &(skin_idx, joint_idx) in &matching_skins {
                        per_skin_duration[skin_idx] = per_skin_duration[skin_idx].max(last_t);
                        let entry =
                            per_skin_channels[skin_idx]
                                .entry(joint_idx)
                                .or_insert_with(|| AnimationChannel {
                                    joint_index: joint_idx,
                                    ..AnimationChannel::default()
                                });
                        entry.scale_interpolation = interp;
                        for (&time_sec, &s) in times.iter().zip(vals.iter()) {
                            entry.scales.push(Keyframe {
                                time_sec,
                                value: Vec3::from_array(s),
                            });
                        }
                    }
                }
                gltf::animation::util::ReadOutputs::MorphTargetWeights(_) => {
                    return Err(AssetError::GltfDecode(format!(
                        "glTF animation '{anim_name}' targets morph weights, which is not supported"
                    )));
                }
            }
        }

        for (skin_idx, ch_map) in per_skin_channels.into_iter().enumerate() {
            if ch_map.is_empty() {
                continue;
            }
            let mut channels: Vec<AnimationChannel> = ch_map.into_values().collect();
            channels.sort_by_key(|c| c.joint_index);
            let clip = AnimationClip {
                name: anim_name.clone(),
                duration_sec: per_skin_duration[skin_idx],
                channels,
            };
            skin_animations[skin_idx].push(clip.clone());
            animations.push(clip);
        }
    }

    // Extract raw embedded image slices (PNG/JPEG/KTX2) without decoding in Rust WASM.
    // Preserve exact 1-to-1 `gltf.images()` indexing so `tex_base + img_idx` always aligns with
    // `t.texture().source().index()` even if an earlier image uses an unsupported external URI.
    let mut images = Vec::new();
    let mut total_image_bytes = 0usize;
    for img in gltf.images() {
        let img_idx = img.index();
        // Color textures (albedo/emissive) use sRGB; normal/ORM data maps remain linear.
        let srgb =
            srgb_image_indices.contains(&img_idx) || !linear_image_indices.contains(&img_idx);
        let name = img
            .name()
            .map(ToString::to_string)
            .unwrap_or_else(|| format!("Image_{img_idx}"));
        let (mime_type, bytes) = match img.source() {
            gltf::image::Source::View { view, mime_type } => {
                let slice = buffer_storage.get(view.buffer().index()).and_then(|buf| {
                    let start = view.offset();
                    let end = start.checked_add(view.length())?;
                    buf.get(start..end).map(|s| s.to_vec())
                });
                (mime_type.to_string(), slice.unwrap_or_default())
            }
            gltf::image::Source::Uri { uri, mime_type } => (
                mime_type.unwrap_or("application/octet-stream").to_string(),
                decode_data_uri_base64(uri).unwrap_or_default(),
            ),
        };
        total_image_bytes = total_image_bytes.checked_add(bytes.len()).ok_or_else(|| {
            AssetError::GltfDecode("glTF embedded image size overflow".to_string())
        })?;
        if total_image_bytes > MAX_GLTF_EMBEDDED_IMAGE_BYTES {
            return Err(AssetError::GltfDecode(format!(
                "glTF embedded image payload ({total_image_bytes} bytes) exceeds import budget ({MAX_GLTF_EMBEDDED_IMAGE_BYTES} bytes)"
            )));
        }
        images.push(EmbeddedImage {
            name,
            mime_type,
            srgb,
            bytes,
        });
    }

    Ok(LoadedSceneAsset {
        meshes,
        materials,
        nodes,
        skeletons,
        skin_animations,
        animations,
        images,
    })
}

fn expand_triangle_strip(raw: &[u32]) -> Vec<u32> {
    if raw.len() < 3 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity((raw.len() - 2) * 3);
    for k in 0..(raw.len() - 2) {
        let (a, b, c) = if k % 2 == 0 {
            (raw[k], raw[k + 1], raw[k + 2])
        } else {
            (raw[k + 1], raw[k], raw[k + 2])
        };
        if a != b && b != c && a != c {
            out.extend_from_slice(&[a, b, c]);
        }
    }
    out
}

fn expand_triangle_fan(raw: &[u32]) -> Vec<u32> {
    if raw.len() < 3 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity((raw.len() - 2) * 3);
    let hub = raw[0];
    for k in 1..(raw.len() - 1) {
        let (b, c) = (raw[k], raw[k + 1]);
        if hub != b && b != c && hub != c {
            out.extend_from_slice(&[hub, b, c]);
        }
    }
    out
}

fn detect_node_cycles(children_map: &[Vec<usize>]) -> Result<(), AssetError> {
    let mut state = vec![0u8; children_map.len()]; // 0 = unvisited, 1 = visiting, 2 = done
    fn dfs(idx: usize, children_map: &[Vec<usize>], state: &mut [u8]) -> Result<(), AssetError> {
        state[idx] = 1;
        for &child in &children_map[idx] {
            match state[child] {
                1 => {
                    return Err(AssetError::GltfDecode(format!(
                        "glTF node hierarchy contains a cycle involving node {child}"
                    )));
                }
                0 => dfs(child, children_map, state)?,
                _ => {}
            }
        }
        state[idx] = 2;
        Ok(())
    }
    for i in 0..children_map.len() {
        if state[i] == 0 {
            dfs(i, children_map, &mut state)?;
        }
    }
    Ok(())
}

fn emit_node_subtree(
    gltf_idx: usize,
    out_parent: Option<usize>,
    all_nodes: &[gltf::Node<'_>],
    children_map: &[Vec<usize>],
    mesh_primitive_ranges: &HashMap<usize, Vec<(usize, usize)>>,
    visited: &mut HashSet<usize>,
    out_nodes: &mut Vec<SceneNodeDef>,
) {
    if !visited.insert(gltf_idx) {
        return;
    }
    let node = &all_nodes[gltf_idx];
    let (translation, rotation, scale) = node.transform().decomposed();
    let (mesh_indices, material_indices) = if let Some(m) = node.mesh() {
        if let Some(entries) = mesh_primitive_ranges.get(&m.index()) {
            (
                entries.iter().map(|(mi, _)| *mi).collect(),
                entries.iter().map(|(_, mati)| *mati).collect(),
            )
        } else {
            (Vec::new(), Vec::new())
        }
    } else {
        (Vec::new(), Vec::new())
    };

    let out_idx = out_nodes.len();
    out_nodes.push(SceneNodeDef {
        name: node
            .name()
            .map(ToString::to_string)
            .unwrap_or_else(|| format!("Node_{gltf_idx}")),
        parent: out_parent,
        translation,
        rotation,
        scale,
        mesh_indices,
        material_indices,
        skin_index: node.skin().map(|s| s.index()),
    });

    for &child_gltf_idx in &children_map[gltf_idx] {
        emit_node_subtree(
            child_gltf_idx,
            Some(out_idx),
            all_nodes,
            children_map,
            mesh_primitive_ranges,
            visited,
            out_nodes,
        );
    }
}

fn decode_data_uri_base64(uri: &str) -> Option<Vec<u8>> {
    let (_, b64) = uri.split_once(";base64,")?;
    let mut out = Vec::with_capacity(b64.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u32;
    for byte in b64.bytes() {
        let val = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | b'\n' | b'\r' | b' ' => continue,
            _ => return None,
        };
        buf = (buf << 6) | u32::from(val);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Constructs a minimal valid binary `.glb` containing a single triangle and node hierarchy.
    fn build_minimal_glb() -> Vec<u8> {
        let positions: [f32; 9] = [0.0, 0.5, 0.0, -0.5, -0.5, 0.0, 0.5, -0.5, 0.0];
        let bin_bytes: Vec<u8> = bytemuck::cast_slice(&positions).to_vec();
        let mut bin_padded = bin_bytes.clone();
        while bin_padded.len() % 4 != 0 {
            bin_padded.push(0);
        }

        let json = format!(
            r#"{{
                "asset": {{ "version": "2.0" }},
                "scene": 0,
                "scenes": [{{ "nodes": [0] }}],
                "nodes": [
                    {{ "name": "Root", "children": [1], "translation": [0.0, 1.0, 0.0] }},
                    {{ "name": "TriangleNode", "mesh": 0 }}
                ],
                "materials": [
                    {{
                        "name": "CopperMat",
                        "pbrMetallicRoughness": {{
                            "baseColorFactor": [0.9, 0.5, 0.3, 1.0],
                            "metallicFactor": 0.85,
                            "roughnessFactor": 0.25
                        }}
                    }}
                ],
                "meshes": [
                    {{
                        "name": "TriMesh",
                        "primitives": [{{ "attributes": {{ "POSITION": 0 }}, "material": 0 }}]
                    }}
                ],
                "buffers": [{{ "byteLength": {} }}],
                "bufferViews": [{{ "buffer": 0, "byteOffset": 0, "byteLength": {} }}],
                "accessors": [{{
                    "bufferView": 0,
                    "componentType": 5126,
                    "count": 3,
                    "type": "VEC3",
                    "min": [-0.5, -0.5, 0.0],
                    "max": [0.5, 0.5, 0.0]
                }}]
            }}"#,
            bin_bytes.len(),
            bin_bytes.len()
        );

        let mut json_padded = json.into_bytes();
        while json_padded.len() % 4 != 0 {
            json_padded.push(b' ');
        }

        let total_len = 12 + 8 + json_padded.len() + 8 + bin_padded.len();
        let mut glb = Vec::with_capacity(total_len);
        glb.extend_from_slice(b"glTF");
        glb.extend_from_slice(&2u32.to_le_bytes());
        glb.extend_from_slice(&(total_len as u32).to_le_bytes());

        glb.extend_from_slice(&(json_padded.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x4E4F534Au32.to_le_bytes()); // JSON
        glb.extend_from_slice(&json_padded);

        glb.extend_from_slice(&(bin_padded.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x004E4942u32.to_le_bytes()); // BIN
        glb.extend_from_slice(&bin_padded);
        glb
    }

    #[test]
    fn loads_glb_hierarchy_mesh_and_pbr_material() {
        let glb = build_minimal_glb();
        let loaded = load_gltf_from_slice(&glb).unwrap();

        assert_eq!(loaded.meshes.len(), 1);
        assert_eq!(loaded.meshes[0].vertices.len(), 3);
        assert_eq!(loaded.materials.len(), 1);
        assert_eq!(loaded.materials[0].name, "CopperMat");
        assert!((loaded.materials[0].metallic - 0.85).abs() < 1e-5);
        assert_eq!(loaded.nodes.len(), 2);
        assert_eq!(loaded.nodes[1].parent, Some(0));
        assert_eq!(loaded.nodes[1].mesh_indices, vec![0]);
    }

    #[test]
    fn loads_glb_with_clearcoat_and_srgb_linear_embedded_images() {
        let positions: [f32; 9] = [0.0, 0.5, 0.0, -0.5, -0.5, 0.0, 0.5, -0.5, 0.0];
        let fake_albedo_png: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        let fake_normal_png: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0B];

        let mut bin = Vec::new();
        bin.extend_from_slice(bytemuck::cast_slice(&positions)); // 0..36
        let albedo_off = bin.len();
        bin.extend_from_slice(&fake_albedo_png); // 36..44
        let normal_off = bin.len();
        bin.extend_from_slice(&fake_normal_png); // 44..52
        while bin.len() % 4 != 0 {
            bin.push(0);
        }

        let json = format!(
            r#"{{
                "asset": {{ "version": "2.0" }},
                "extensionsUsed": ["KHR_materials_clearcoat"],
                "scene": 0,
                "scenes": [{{ "nodes": [0] }}],
                "nodes": [{{ "name": "CoatedTri", "mesh": 0 }}],
                "images": [
                    {{ "name": "AlbedoTex", "mimeType": "image/png", "bufferView": 1 }},
                    {{ "name": "NormalTex", "mimeType": "image/png", "bufferView": 2 }}
                ],
                "textures": [
                    {{ "source": 1 }},
                    {{ "source": 0 }}
                ],
                "materials": [
                    {{
                        "name": "ClearcoatPaint",
                        "doubleSided": true,
                        "pbrMetallicRoughness": {{
                            "baseColorTexture": {{ "index": 1 }},
                            "metallicFactor": 0.4,
                            "roughnessFactor": 0.25
                        }},
                        "normalTexture": {{ "index": 0 }},
                        "extensions": {{
                            "KHR_materials_clearcoat": {{
                                "clearcoatFactor": 0.9,
                                "clearcoatRoughnessFactor": 0.08
                            }}
                        }}
                    }}
                ],
                "meshes": [{{
                    "name": "TriMesh",
                    "primitives": [{{ "attributes": {{ "POSITION": 0 }}, "material": 0 }}]
                }}],
                "buffers": [{{ "byteLength": {} }}],
                "bufferViews": [
                    {{ "buffer": 0, "byteOffset": 0, "byteLength": 36 }},
                    {{ "buffer": 0, "byteOffset": {albedo_off}, "byteLength": 8 }},
                    {{ "buffer": 0, "byteOffset": {normal_off}, "byteLength": 8 }}
                ],
                "accessors": [{{
                    "bufferView": 0,
                    "componentType": 5126,
                    "count": 3,
                    "type": "VEC3",
                    "min": [-0.5, -0.5, 0.0],
                    "max": [0.5, 0.5, 0.0]
                }}]
            }}"#,
            bin.len()
        );
        let mut json_padded = json.into_bytes();
        while json_padded.len() % 4 != 0 {
            json_padded.push(b' ');
        }
        let total_len = 12 + 8 + json_padded.len() + 8 + bin.len();
        let mut glb = Vec::with_capacity(total_len);
        glb.extend_from_slice(b"glTF");
        glb.extend_from_slice(&2u32.to_le_bytes());
        glb.extend_from_slice(&(total_len as u32).to_le_bytes());
        glb.extend_from_slice(&(json_padded.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x4E4F534Au32.to_le_bytes());
        glb.extend_from_slice(&json_padded);
        glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x004E4942u32.to_le_bytes());
        glb.extend_from_slice(&bin);

        let loaded = load_gltf_from_slice(&glb).unwrap();
        assert_eq!(loaded.materials.len(), 1);
        let mat = &loaded.materials[0];
        assert!(mat.double_sided);
        assert!((mat.clearcoat - 0.9).abs() < 1e-4);
        assert!((mat.clearcoat_roughness - 0.08).abs() < 1e-4);
        // Material slots must resolve to `images[]` indices (0 = AlbedoTex, 1 = NormalTex), not `textures[]`.
        assert_eq!(mat.base_color_texture, Some(0));
        assert_eq!(mat.normal_texture, Some(1));
        assert_eq!(loaded.images.len(), 2);
        assert!(loaded.images[0].srgb, "Albedo image must be sRGB");
        assert!(!loaded.images[1].srgb, "Normal map image must be linear");
        assert_eq!(loaded.images[0].bytes, fake_albedo_png);
        assert_eq!(loaded.images[1].bytes, fake_normal_png);
    }

    #[test]
    fn preserves_image_indices_when_earlier_image_is_external_uri() {
        let positions: [f32; 9] = [0.0, 0.5, 0.0, -0.5, -0.5, 0.0, 0.5, -0.5, 0.0];
        let embedded: [u8; 4] = [0x89, b'P', b'N', b'G'];
        let mut bin = Vec::new();
        for p in positions {
            bin.extend_from_slice(&p.to_le_bytes());
        }
        bin.extend_from_slice(&embedded);
        let json = format!(
            r#"{{
                "asset": {{"version": "2.0"}},
                "scene": 0, "scenes": [{{"nodes": [0]}}],
                "nodes": [{{"name": "Tri", "mesh": 0}}],
                "images": [
                    {{"uri": "external_missing.png"}},
                    {{"mimeType": "image/png", "bufferView": 1}}
                ],
                "textures": [{{"source": 1}}],
                "materials": [{{"pbrMetallicRoughness": {{"baseColorTexture": {{"index": 0}}}}}}],
                "meshes": [{{"primitives": [{{"attributes": {{"POSITION": 0}}, "material": 0}}]}}],
                "buffers": [{{"byteLength": {}}}],
                "bufferViews": [
                    {{"buffer": 0, "byteOffset": 0, "byteLength": 36}},
                    {{"buffer": 0, "byteOffset": 36, "byteLength": 4}}
                ],
                "accessors": [{{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [-0.5, -0.5, 0.0], "max": [0.5, 0.5, 0.0]}}]
            }}"#,
            bin.len()
        );
        let mut jp = json.into_bytes();
        while jp.len() % 4 != 0 {
            jp.push(b' ');
        }
        let total = 12 + 8 + jp.len() + 8 + bin.len();
        let mut glb = Vec::with_capacity(total);
        glb.extend_from_slice(b"glTF");
        glb.extend_from_slice(&2u32.to_le_bytes());
        glb.extend_from_slice(&(total as u32).to_le_bytes());
        glb.extend_from_slice(&(jp.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x4E4F534Au32.to_le_bytes());
        glb.extend_from_slice(&jp);
        glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x004E4942u32.to_le_bytes());
        glb.extend_from_slice(&bin);

        let loaded = load_gltf_from_slice(&glb).unwrap();
        assert_eq!(loaded.materials[0].base_color_texture, Some(1));
        assert_eq!(loaded.images.len(), 2);
        assert!(loaded.images[0].bytes.is_empty());
        assert_eq!(loaded.images[1].bytes, embedded);
    }

    fn pack_glb(json: &str, bin: &[u8]) -> Vec<u8> {
        let mut jp = json.as_bytes().to_vec();
        while jp.len() % 4 != 0 {
            jp.push(b' ');
        }
        let mut bp = bin.to_vec();
        while bp.len() % 4 != 0 {
            bp.push(0);
        }
        let total = 12 + 8 + jp.len() + 8 + bp.len();
        let mut glb = Vec::with_capacity(total);
        glb.extend_from_slice(b"glTF");
        glb.extend_from_slice(&2u32.to_le_bytes());
        glb.extend_from_slice(&(total as u32).to_le_bytes());
        glb.extend_from_slice(&(jp.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x4E4F534Au32.to_le_bytes());
        glb.extend_from_slice(&jp);
        glb.extend_from_slice(&(bp.len() as u32).to_le_bytes());
        glb.extend_from_slice(&0x004E4942u32.to_le_bytes());
        glb.extend_from_slice(&bp);
        glb
    }

    #[test]
    fn preserves_child_before_parent_hierarchy_and_selected_scene_isolation() {
        let positions: [f32; 9] = [0.0, 0.5, 0.0, -0.5, -0.5, 0.0, 0.5, -0.5, 0.0];
        let bin = bytemuck::cast_slice(&positions);
        // Node 0 = Child, Node 1 = Parent (Parent.children = [0]), Node 2 = UnusedSceneNode in scene 1
        let json = format!(
            r#"{{
                "asset": {{"version": "2.0"}},
                "scene": 0,
                "scenes": [
                    {{"nodes": [1]}},
                    {{"nodes": [2]}}
                ],
                "nodes": [
                    {{"name": "Child", "translation": [0.0, 2.0, 0.0], "mesh": 0}},
                    {{"name": "Parent", "translation": [10.0, 0.0, 0.0], "children": [0]}},
                    {{"name": "UnusedSceneNode", "translation": [99.0, 0.0, 0.0]}}
                ],
                "meshes": [{{"primitives": [{{"attributes": {{"POSITION": 0}}}}]}}],
                "buffers": [{{"byteLength": {}}}],
                "bufferViews": [{{"buffer": 0, "byteOffset": 0, "byteLength": {}}}],
                "accessors": [{{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [-0.5,-0.5,0], "max": [0.5,0.5,0]}}]
            }}"#,
            bin.len(),
            bin.len()
        );
        let loaded = load_gltf_from_slice(&pack_glb(&json, bin)).expect("valid reordered glTF");
        assert_eq!(
            loaded.nodes.len(),
            2,
            "unused scene 1 node must not be emitted"
        );
        assert_eq!(loaded.nodes[0].name, "Parent");
        assert_eq!(loaded.nodes[0].parent, None);
        assert_eq!(loaded.nodes[1].name, "Child");
        assert_eq!(loaded.nodes[1].parent, Some(0));
    }

    #[test]
    fn separates_default_material_from_material_zero_and_converts_triangle_strips() {
        let quad: [f32; 12] = [0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0];
        let bin = bytemuck::cast_slice(&quad);
        let json = format!(
            r#"{{
                "asset": {{"version": "2.0"}},
                "scene": 0,
                "scenes": [{{"nodes": [0]}}],
                "nodes": [{{"name": "Quad", "mesh": 0}}],
                "materials": [
                    {{"name": "ExplicitRed", "pbrMetallicRoughness": {{"baseColorFactor": [1.0, 0.0, 0.0, 1.0]}}}}
                ],
                "meshes": [{{
                    "primitives": [
                        {{"attributes": {{"POSITION": 0}}, "mode": 5, "material": 0}},
                        {{"attributes": {{"POSITION": 0}}, "mode": 6}}
                    ]
                }}],
                "buffers": [{{"byteLength": {}}}],
                "bufferViews": [{{"buffer": 0, "byteOffset": 0, "byteLength": {}}}],
                "accessors": [{{"bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3", "min": [0,0,0], "max": [1,1,0]}}]
            }}"#,
            bin.len(),
            bin.len()
        );
        let loaded = load_gltf_from_slice(&pack_glb(&json, bin)).expect("valid strip/fan glTF");
        assert_eq!(loaded.materials.len(), 2);
        assert_eq!(loaded.materials[0].name, "ExplicitRed");
        assert_eq!(loaded.materials[1].name, "DefaultGltfMaterial");
        assert_eq!(loaded.materials[1].base_color, [1.0, 1.0, 1.0, 1.0]);
        assert_eq!(loaded.nodes[0].material_indices, vec![0, 1]);
        // TriangleStrip [0,1,2,3] -> [0,1,2, 2,1,3]
        assert_eq!(loaded.meshes[0].indices, vec![0, 1, 2, 2, 1, 3]);
        // TriangleFan [0,1,2,3] -> [0,1,2, 0,2,3]
        assert_eq!(loaded.meshes[1].indices, vec![0, 1, 2, 0, 2, 3]);

        // Lines topology (mode 1) must be explicitly rejected.
        let lines_json = json.replace(r#""mode": 5"#, r#""mode": 1"#);
        assert!(load_gltf_from_slice(&pack_glb(&lines_json, bin)).is_err());
    }

    #[test]
    fn isolates_multi_skin_animations_supports_step_and_rejects_cubicspline() {
        let mut bin = Vec::new();
        // View 0: 3 vertex positions (36 bytes)
        let positions: [f32; 9] = [0.0, 0.5, 0.0, -0.5, -0.5, 0.0, 0.5, -0.5, 0.0];
        bin.extend_from_slice(bytemuck::cast_slice(&positions));
        // View 1: 2 keyframe timestamps [0.0, 1.0] (8 bytes)
        let times_off = bin.len();
        let times: [f32; 2] = [0.0, 1.0];
        bin.extend_from_slice(bytemuck::cast_slice(&times));
        // View 2: Skin A translations [0,0,0] -> [10,0,0] (24 bytes)
        let trans_a_off = bin.len();
        let trans_a: [f32; 6] = [0.0, 0.0, 0.0, 10.0, 0.0, 0.0];
        bin.extend_from_slice(bytemuck::cast_slice(&trans_a));
        // View 3: Skin B translations [0,0,0] -> [0,20,0] (24 bytes)
        let trans_b_off = bin.len();
        let trans_b: [f32; 6] = [0.0, 0.0, 0.0, 0.0, 20.0, 0.0];
        bin.extend_from_slice(bytemuck::cast_slice(&trans_b));

        let json = format!(
            r#"{{
                "asset": {{"version": "2.0"}},
                "scene": 0,
                "scenes": [{{"nodes": [0, 1, 2, 3]}}],
                "nodes": [
                    {{"name": "SkinAJoint0"}},
                    {{"name": "SkinBJoint0"}},
                    {{"name": "MeshA", "mesh": 0, "skin": 0}},
                    {{"name": "MeshB", "mesh": 0, "skin": 1}}
                ],
                "skins": [
                    {{"name": "SkinA", "joints": [0]}},
                    {{"name": "SkinB", "joints": [1]}}
                ],
                "animations": [
                    {{
                        "name": "AnimA_Step",
                        "samplers": [{{"input": 1, "output": 2, "interpolation": "STEP"}}],
                        "channels": [{{"sampler": 0, "target": {{"node": 0, "path": "translation"}}}}]
                    }},
                    {{
                        "name": "AnimB_Linear",
                        "samplers": [{{"input": 1, "output": 3, "interpolation": "LINEAR"}}],
                        "channels": [{{"sampler": 0, "target": {{"node": 1, "path": "translation"}}}}]
                    }}
                ],
                "meshes": [{{"primitives": [{{"attributes": {{"POSITION": 0}}}}]}}],
                "buffers": [{{"byteLength": {}}}],
                "bufferViews": [
                    {{"buffer": 0, "byteOffset": 0, "byteLength": 36}},
                    {{"buffer": 0, "byteOffset": {times_off}, "byteLength": 8}},
                    {{"buffer": 0, "byteOffset": {trans_a_off}, "byteLength": 24}},
                    {{"buffer": 0, "byteOffset": {trans_b_off}, "byteLength": 24}}
                ],
                "accessors": [
                    {{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [-0.5,-0.5,0], "max": [0.5,0.5,0]}},
                    {{"bufferView": 1, "componentType": 5126, "count": 2, "type": "SCALAR", "min": [0.0], "max": [1.0]}},
                    {{"bufferView": 2, "componentType": 5126, "count": 2, "type": "VEC3"}},
                    {{"bufferView": 3, "componentType": 5126, "count": 2, "type": "VEC3"}}
                ]
            }}"#,
            bin.len()
        );

        let loaded = load_gltf_from_slice(&pack_glb(&json, &bin)).expect("multi-skin glTF");
        assert_eq!(loaded.skeletons.len(), 2);
        assert_eq!(loaded.skin_animations.len(), 2);
        assert_eq!(loaded.skin_animations[0].len(), 1);
        assert_eq!(loaded.skin_animations[0][0].name, "AnimA_Step");
        assert_eq!(loaded.skin_animations[1].len(), 1);
        assert_eq!(loaded.skin_animations[1][0].name, "AnimB_Linear");

        // At t = 0.5: Skin A (STEP) stays at [0,0,0], Skin B (LINEAR) reaches [0,10,0].
        let mats_a =
            loaded.skeletons[0].evaluate_skin_matrices(Some(&loaded.skin_animations[0][0]), 0.5);
        let mats_b =
            loaded.skeletons[1].evaluate_skin_matrices(Some(&loaded.skin_animations[1][0]), 0.5);
        assert!((mats_a[0].w_axis.x - 0.0).abs() < 1e-4);
        assert!((mats_b[0].w_axis.y - 10.0).abs() < 1e-4);

        // CUBICSPLINE must be explicitly rejected.
        let cubic_json = json.replace(r#""LINEAR""#, r#""CUBICSPLINE""#);
        assert!(load_gltf_from_slice(&pack_glb(&cubic_json, &bin)).is_err());

        // Non-joint node animation (targeting MeshA node 2) must be explicitly rejected.
        let non_joint_json = json.replace(
            r#""node": 1, "path": "translation""#,
            r#""node": 2, "path": "translation""#,
        );
        assert!(load_gltf_from_slice(&pack_glb(&non_joint_json, &bin)).is_err());
    }
}
