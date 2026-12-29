use crate::error::AssetError;
use crate::skeleton::{AnimationChannel, AnimationClip, Joint, Keyframe, Skeleton};
use glam::{Mat4, Quat, Vec3};
use std::collections::HashMap;

const CHUNK_SKELETON_HEADER: u16 = 0x1000;
const CHUNK_SKELETON_BONE: u16 = 0x2000;
const CHUNK_SKELETON_BONE_PARENT: u16 = 0x3000;

/// Parses a classic OGRE `.skeleton.xml` document into a [`Skeleton`] and its [`AnimationClip`]s.
pub fn parse_ogre_skeleton_xml(xml: &str) -> Result<(Skeleton, Vec<AnimationClip>), AssetError> {
    let mut joints: Vec<Joint> = Vec::new();
    let mut bone_name_to_idx: HashMap<String, usize> = HashMap::new();
    let mut animations: Vec<AnimationClip> = Vec::new();

    let mut cur_bone: Option<(String, Vec3, Quat)> = None;
    let mut pending_rot_angle: Option<f32> = None;

    let mut cur_anim: Option<AnimationClip> = None;
    let mut cur_track: Option<AnimationChannel> = None;
    let mut cur_kf_time: Option<f32> = None;
    let mut cur_kf_rot_angle: Option<f32> = None;

    for raw in xml.split('<') {
        let tag = raw.split('>').next().unwrap_or("").trim();
        if tag.is_empty() || tag.starts_with('?') || tag.starts_with('!') {
            continue;
        }
        let self_closing = tag.ends_with('/');
        let clean = tag.trim_end_matches('/').trim();

        if clean.starts_with("bone ") && cur_anim.is_none() {
            let name = attr_str(clean, "name").unwrap_or("Bone").to_string();
            cur_bone = Some((name, Vec3::ZERO, Quat::IDENTITY));
            pending_rot_angle = None;
            if self_closing {
                finalize_bone(&mut cur_bone, &mut joints, &mut bone_name_to_idx);
            }
        } else if clean == "/bone" {
            finalize_bone(&mut cur_bone, &mut joints, &mut bone_name_to_idx);
        } else if clean.starts_with("position ") && cur_bone.is_some() {
            if let Some((_, ref mut pos, _)) = cur_bone {
                *pos = Vec3::new(
                    attr_f32(clean, "x").unwrap_or(0.0),
                    attr_f32(clean, "y").unwrap_or(0.0),
                    attr_f32(clean, "z").unwrap_or(0.0),
                );
            }
        } else if clean.starts_with("rotation ") && cur_bone.is_some() {
            pending_rot_angle = attr_f32(clean, "angle");
        } else if clean.starts_with("axis ") && cur_bone.is_some() {
            if let (Some((_, _, ref mut rot)), Some(angle)) = (&mut cur_bone, pending_rot_angle) {
                let axis = Vec3::new(
                    attr_f32(clean, "x").unwrap_or(0.0),
                    attr_f32(clean, "y").unwrap_or(1.0),
                    attr_f32(clean, "z").unwrap_or(0.0),
                )
                .normalize_or_zero();
                if axis.length_squared() > 1e-4 {
                    *rot = Quat::from_axis_angle(axis, angle);
                }
            }
        } else if clean.starts_with("boneparent ") {
            if let (Some(child), Some(parent)) =
                (attr_str(clean, "bone"), attr_str(clean, "parent"))
            {
                if let (Some(&ci), Some(&pi)) =
                    (bone_name_to_idx.get(child), bone_name_to_idx.get(parent))
                {
                    joints[ci].parent = Some(pi);
                }
            }
        } else if clean.starts_with("animation ") {
            let name = attr_str(clean, "name").unwrap_or("Anim").to_string();
            let length = attr_f32(clean, "length").unwrap_or(1.0).max(0.0);
            cur_anim = Some(AnimationClip {
                name,
                duration_sec: length,
                channels: Vec::new(),
            });
        } else if clean == "/animation" {
            if let Some(anim) = cur_anim.take() {
                animations.push(anim);
            }
        } else if clean.starts_with("track ") && cur_anim.is_some() {
            let bone_name = attr_str(clean, "bone").unwrap_or("");
            if let Some(&ji) = bone_name_to_idx.get(bone_name) {
                cur_track = Some(AnimationChannel {
                    joint_index: ji,
                    ..AnimationChannel::default()
                });
            }
        } else if clean == "/track" {
            if let (Some(ref mut anim), Some(track)) = (&mut cur_anim, cur_track.take()) {
                anim.channels.push(track);
            }
        } else if clean.starts_with("keyframe ") && cur_track.is_some() {
            cur_kf_time = attr_f32(clean, "time");
            cur_kf_rot_angle = None;
        } else if clean == "/keyframe" {
            cur_kf_time = None;
            cur_kf_rot_angle = None;
        } else if clean.starts_with("translate ") {
            if let (Some(ref mut track), Some(time_sec)) = (&mut cur_track, cur_kf_time) {
                let offset = Vec3::new(
                    attr_f32(clean, "x").unwrap_or(0.0),
                    attr_f32(clean, "y").unwrap_or(0.0),
                    attr_f32(clean, "z").unwrap_or(0.0),
                );
                let rest = joints[track.joint_index].rest_translation;
                track.translations.push(Keyframe {
                    time_sec,
                    value: rest + offset,
                });
            }
        } else if clean.starts_with("rotate ") && cur_track.is_some() {
            cur_kf_rot_angle = attr_f32(clean, "angle");
        } else if clean.starts_with("axis ") && cur_track.is_some() {
            if let (Some(ref mut track), Some(time_sec), Some(angle)) =
                (&mut cur_track, cur_kf_time, cur_kf_rot_angle)
            {
                let axis = Vec3::new(
                    attr_f32(clean, "x").unwrap_or(0.0),
                    attr_f32(clean, "y").unwrap_or(1.0),
                    attr_f32(clean, "z").unwrap_or(0.0),
                )
                .normalize_or_zero();
                if axis.length_squared() > 1e-4 {
                    let rest = joints[track.joint_index].rest_rotation;
                    track.rotations.push(Keyframe {
                        time_sec,
                        value: (rest * Quat::from_axis_angle(axis, angle)).normalize(),
                    });
                }
            }
        }
    }

    if joints.is_empty() {
        return Err(AssetError::OgreXmlParse(
            "no <bone> elements found in .skeleton.xml".to_string(),
        ));
    }

    compute_inverse_bind_matrices(&mut joints);
    Ok((
        Skeleton {
            name: "OgreXmlSkeleton".to_string(),
            joints,
        },
        animations,
    ))
}

/// Parses a classic binary OGRE `.skeleton` (`[Serializer_v1.10]` / `[Serializer_v1.80]`) buffer.
pub fn parse_ogre_binary_skeleton(bytes: &[u8]) -> Result<Skeleton, AssetError> {
    if bytes.len() < 8 {
        return Err(AssetError::OgreXmlParse(
            "binary .skeleton buffer too short".to_string(),
        ));
    }
    let header_id = u16::from_le_bytes([bytes[0], bytes[1]]);
    if header_id != CHUNK_SKELETON_HEADER {
        return Err(AssetError::OgreXmlParse(
            "invalid binary .skeleton header chunk ID".to_string(),
        ));
    }
    let mut pos = 2usize;
    while pos < bytes.len() && bytes[pos] != b'\n' {
        pos += 1;
    }
    if pos >= bytes.len() {
        return Err(AssetError::OgreXmlParse(
            "unterminated binary .skeleton version string".to_string(),
        ));
    }
    pos += 1;

    let mut joints: Vec<Joint> = Vec::new();
    let mut handle_to_idx: HashMap<u16, usize> = HashMap::new();

    while pos + 6 <= bytes.len() {
        let chunk_id = u16::from_le_bytes([bytes[pos], bytes[pos + 1]]);
        let chunk_len = u32::from_le_bytes([
            bytes[pos + 2],
            bytes[pos + 3],
            bytes[pos + 4],
            bytes[pos + 5],
        ]) as usize;
        let Some(end) = pos.checked_add(chunk_len) else {
            break;
        };
        if chunk_len < 6 || end > bytes.len() {
            break;
        }
        let body = &bytes[pos + 6..end];
        match chunk_id {
            CHUNK_SKELETON_BONE => {
                if let Some((handle, joint)) = parse_binary_bone_chunk(body) {
                    let idx = joints.len();
                    handle_to_idx.insert(handle, idx);
                    joints.push(joint);
                }
            }
            CHUNK_SKELETON_BONE_PARENT if body.len() >= 4 => {
                let child_h = u16::from_le_bytes([body[0], body[1]]);
                let parent_h = u16::from_le_bytes([body[2], body[3]]);
                if let (Some(&ci), Some(&pi)) =
                    (handle_to_idx.get(&child_h), handle_to_idx.get(&parent_h))
                {
                    joints[ci].parent = Some(pi);
                }
            }
            _ => {}
        }
        pos += chunk_len;
    }

    if joints.is_empty() {
        return Err(AssetError::OgreXmlParse(
            "no bones found in binary .skeleton".to_string(),
        ));
    }

    compute_inverse_bind_matrices(&mut joints);
    Ok(Skeleton {
        name: "OgreBinarySkeleton".to_string(),
        joints,
    })
}

fn parse_binary_bone_chunk(body: &[u8]) -> Option<(u16, Joint)> {
    let nl = body.iter().position(|&b| b == b'\n')?;
    let name = std::str::from_utf8(&body[..nl]).ok()?.to_string();
    let rest = &body[nl + 1..];
    // handle (2) + pos (12) + quat (16) = 30 bytes minimum
    if rest.len() < 30 {
        return None;
    }
    let handle = u16::from_le_bytes([rest[0], rest[1]]);
    let rf = |off: usize| -> f32 {
        f32::from_le_bytes([rest[off], rest[off + 1], rest[off + 2], rest[off + 3]])
    };
    let pos = Vec3::new(rf(2), rf(6), rf(10));
    let rot = Quat::from_xyzw(rf(14), rf(18), rf(22), rf(26)).normalize();
    let scale = if rest.len() >= 42 {
        Vec3::new(rf(30), rf(34), rf(38))
    } else {
        Vec3::ONE
    };
    Some((
        handle,
        Joint {
            name,
            parent: None,
            inverse_bind_matrix: Mat4::IDENTITY,
            rest_translation: pos,
            rest_rotation: rot,
            rest_scale: scale,
        },
    ))
}

fn finalize_bone(
    cur_bone: &mut Option<(String, Vec3, Quat)>,
    joints: &mut Vec<Joint>,
    map: &mut HashMap<String, usize>,
) {
    if let Some((name, pos, rot)) = cur_bone.take() {
        let idx = joints.len();
        map.insert(name.clone(), idx);
        joints.push(Joint {
            name,
            parent: None,
            inverse_bind_matrix: Mat4::IDENTITY,
            rest_translation: pos,
            rest_rotation: rot,
            rest_scale: Vec3::ONE,
        });
    }
}

fn compute_inverse_bind_matrices(joints: &mut [Joint]) {
    let count = joints.len();
    let mut globals = vec![Mat4::IDENTITY; count];
    // 0 = unvisited, 1 = visiting (active cycle guard), 2 = resolved
    let mut visit_state = vec![0u8; count];
    // The importer runs before palette limits can be applied. A reverse-ordered
    // hierarchy can require the whole chain at once, even when there are no cycles.
    let mut chain = Vec::new();
    for i in 0..count {
        let mut cursor = Some(i);
        while let Some(j) = cursor.filter(|&j| j < count && visit_state[j] == 0) {
            visit_state[j] = 1;
            chain.push(j);
            cursor = joints[j].parent;
        }
        // An edge back into the current chain is ignored just like a missing parent.
        let mut parent = cursor
            .filter(|&j| j < count && visit_state[j] == 2)
            .map_or(Mat4::IDENTITY, |j| globals[j]);
        while let Some(j) = chain.pop() {
            let joint = &joints[j];
            let rot = if joint.rest_rotation.length_squared() > 1e-8 {
                joint.rest_rotation.normalize()
            } else {
                Quat::IDENTITY
            };
            let local = Mat4::from_scale_rotation_translation(
                joint.rest_scale,
                rot,
                joint.rest_translation,
            );
            globals[j] = parent * local;
            visit_state[j] = 2;
            parent = globals[j];
        }
    }
    for (j, g) in joints.iter_mut().zip(globals) {
        j.inverse_bind_matrix = g.inverse();
    }
}

fn attr_str<'a>(tag: &'a str, key: &str) -> Option<&'a str> {
    let needle = format!("{key}=\"");
    let mut search_offset = 0usize;
    while let Some(rel) = tag[search_offset..].find(&needle) {
        let match_pos = search_offset + rel;
        let boundary_ok = match_pos == 0 || tag.as_bytes()[match_pos - 1].is_ascii_whitespace();
        let value_start = match_pos + needle.len();
        if boundary_ok {
            let end = tag[value_start..].find('"')?;
            return Some(&tag[value_start..value_start + end]);
        }
        search_offset = value_start;
    }
    None
}

fn attr_f32(tag: &str, key: &str) -> Option<f32> {
    attr_str(tag, key)?.parse::<f32>().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_classic_ogre_skeleton_xml_and_evaluates_animation() {
        let xml = r#"
        <skeleton>
          <bones>
            <bone id="0" name="Root">
              <position x="0" y="0" z="0" />
              <rotation angle="0"><axis x="0" y="1" z="0" /></rotation>
            </bone>
            <bone id="1" name="Upper">
              <position x="0" y="2" z="0" />
              <rotation angle="0"><axis x="0" y="1" z="0" /></rotation>
            </bone>
          </bones>
          <bonehierarchy>
            <boneparent bone="Upper" parent="Root" />
          </bonehierarchy>
          <animations>
            <animation name="Bounce" length="1.0">
              <tracks>
                <track bone="Root">
                  <keyframes>
                    <keyframe time="0.0"><translate x="0" y="0" z="0" /></keyframe>
                    <keyframe time="1.0"><translate x="0" y="2" z="0" /></keyframe>
                  </keyframes>
                </track>
              </tracks>
            </animation>
          </animations>
        </skeleton>
        "#;

        let (skel, anims) = parse_ogre_skeleton_xml(xml).unwrap();
        assert_eq!(skel.joints.len(), 2);
        assert_eq!(skel.joints[1].parent, Some(0));
        assert_eq!(anims.len(), 1);
        let mats = skel.evaluate_skin_matrices(Some(&anims[0]), 0.5);
        let p = mats[1].transform_point3(Vec3::new(0.0, 2.0, 0.0));
        assert!((p - Vec3::new(0.0, 3.0, 0.0)).length() < 1e-4);
    }

    #[test]
    fn parses_binary_ogre_skeleton() {
        let mut buf = Vec::new();
        buf.extend_from_slice(&CHUNK_SKELETON_HEADER.to_le_bytes());
        buf.extend_from_slice(b"[Serializer_v1.80]\n");

        let make_bone = |name: &str, handle: u16, pos: [f32; 3]| -> Vec<u8> {
            let mut body = Vec::new();
            body.extend_from_slice(name.as_bytes());
            body.push(b'\n');
            body.extend_from_slice(&handle.to_le_bytes());
            for v in pos {
                body.extend_from_slice(&v.to_le_bytes());
            }
            for q in [0.0f32, 0.0, 0.0, 1.0] {
                body.extend_from_slice(&q.to_le_bytes());
            }
            let total_len = (6 + body.len()) as u32;
            let mut chunk = Vec::new();
            chunk.extend_from_slice(&CHUNK_SKELETON_BONE.to_le_bytes());
            chunk.extend_from_slice(&total_len.to_le_bytes());
            chunk.extend_from_slice(&body);
            chunk
        };

        buf.extend_from_slice(&make_bone("Root", 0, [0.0, 0.0, 0.0]));
        buf.extend_from_slice(&make_bone("Tip", 1, [0.0, 1.5, 0.0]));

        let mut parent_chunk = Vec::new();
        parent_chunk.extend_from_slice(&CHUNK_SKELETON_BONE_PARENT.to_le_bytes());
        parent_chunk.extend_from_slice(&10u32.to_le_bytes());
        parent_chunk.extend_from_slice(&1u16.to_le_bytes());
        parent_chunk.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&parent_chunk);

        let skel = parse_ogre_binary_skeleton(&buf).unwrap();
        assert_eq!(skel.joints.len(), 2);
        assert_eq!(skel.joints[1].parent, Some(0));
    }

    #[test]
    fn handles_cyclic_ogre_skeleton_xml_without_stack_overflow() {
        let xml = r#"
        <skeleton>
          <bones>
            <bone id="0" name="A"><position qx="99" x="1" y="0" z="0" /></bone>
            <bone id="1" name="B"><position x="2" y="0" z="0" /></bone>
          </bones>
          <bonehierarchy>
            <boneparent bone="A" parent="B" />
            <boneparent bone="B" parent="A" />
          </bonehierarchy>
        </skeleton>
        "#;
        let (skel, _) = parse_ogre_skeleton_xml(xml).unwrap();
        assert_eq!(skel.joints.len(), 2);
        assert!((skel.joints[0].rest_translation.x - 1.0).abs() < 1e-5);
        assert!(skel.joints[0].inverse_bind_matrix.is_finite());
        assert!(skel.joints[1].inverse_bind_matrix.is_finite());
    }
}
