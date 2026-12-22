use glam::{Mat4, Quat, Vec3};

#[derive(Debug, Clone)]
pub struct Joint {
    pub name: String,
    pub parent: Option<usize>,
    pub inverse_bind_matrix: Mat4,
    pub rest_translation: Vec3,
    pub rest_rotation: Quat,
    pub rest_scale: Vec3,
}

#[derive(Debug, Clone)]
pub struct Keyframe<T> {
    pub time_sec: f32,
    pub value: T,
}

#[derive(Debug, Clone)]
pub struct AnimationChannel {
    pub joint_index: usize,
    pub translations: Vec<Keyframe<Vec3>>,
    pub rotations: Vec<Keyframe<Quat>>,
    pub scales: Vec<Keyframe<Vec3>>,
}

#[derive(Debug, Clone)]
pub struct AnimationClip {
    pub name: String,
    pub duration_sec: f32,
    pub channels: Vec<AnimationChannel>,
}

/// Skeletal hierarchy supporting linear / slerp keyframe evaluation for GPU skinning.
#[derive(Debug, Clone, Default)]
pub struct Skeleton {
    pub name: String,
    pub joints: Vec<Joint>,
}

impl Skeleton {
    /// Evaluates world-space skinning matrices (`global_joint * inverse_bind_matrix`) at `time_sec`.
    pub fn evaluate_skin_matrices(&self, clip: Option<&AnimationClip>, time_sec: f32) -> Vec<Mat4> {
        let count = self.joints.len();
        if count == 0 {
            return Vec::new();
        }

        let mut translations: Vec<Vec3> = self.joints.iter().map(|j| j.rest_translation).collect();
        let mut rotations: Vec<Quat> = self.joints.iter().map(|j| j.rest_rotation).collect();
        let mut scales: Vec<Vec3> = self.joints.iter().map(|j| j.rest_scale).collect();

        if let Some(anim) = clip {
            let t = if anim.duration_sec > 1e-6 {
                time_sec.rem_euclid(anim.duration_sec)
            } else {
                0.0
            };

            for ch in &anim.channels {
                if ch.joint_index >= count {
                    continue;
                }
                if let Some(v) = sample_vec3(&ch.translations, t) {
                    translations[ch.joint_index] = v;
                }
                if let Some(q) = sample_quat(&ch.rotations, t) {
                    rotations[ch.joint_index] = q;
                }
                if let Some(s) = sample_vec3(&ch.scales, t) {
                    scales[ch.joint_index] = s;
                }
            }
        }

        let mut globals = vec![Mat4::IDENTITY; count];
        let mut resolved = vec![false; count];
        for i in 0..count {
            resolve_joint_global(
                i,
                &self.joints,
                &translations,
                &rotations,
                &scales,
                &mut globals,
                &mut resolved,
            );
        }

        globals
            .into_iter()
            .zip(self.joints.iter())
            .map(|(global, joint)| global * joint.inverse_bind_matrix)
            .collect()
    }
}

fn resolve_joint_global(
    idx: usize,
    joints: &[Joint],
    t: &[Vec3],
    r: &[Quat],
    s: &[Vec3],
    globals: &mut [Mat4],
    resolved: &mut [bool],
) {
    if resolved[idx] {
        return;
    }
    let parent_mat = if let Some(p) = joints[idx].parent {
        if p < joints.len() && p != idx {
            resolve_joint_global(p, joints, t, r, s, globals, resolved);
            globals[p]
        } else {
            Mat4::IDENTITY
        }
    } else {
        Mat4::IDENTITY
    };
    let local = Mat4::from_scale_rotation_translation(s[idx], r[idx].normalize(), t[idx]);
    globals[idx] = parent_mat * local;
    resolved[idx] = true;
}

fn sample_vec3(frames: &[Keyframe<Vec3>], t: f32) -> Option<Vec3> {
    if frames.is_empty() {
        return None;
    }
    if frames.len() == 1 || t <= frames[0].time_sec {
        return Some(frames[0].value);
    }
    for pair in frames.windows(2) {
        if t <= pair[1].time_sec {
            let span = (pair[1].time_sec - pair[0].time_sec).max(1e-6);
            let alpha = ((t - pair[0].time_sec) / span).clamp(0.0, 1.0);
            return Some(pair[0].value.lerp(pair[1].value, alpha));
        }
    }
    frames.last().map(|k| k.value)
}

fn sample_quat(frames: &[Keyframe<Quat>], t: f32) -> Option<Quat> {
    if frames.is_empty() {
        return None;
    }
    if frames.len() == 1 || t <= frames[0].time_sec {
        return Some(frames[0].value.normalize());
    }
    for pair in frames.windows(2) {
        if t <= pair[1].time_sec {
            let span = (pair[1].time_sec - pair[0].time_sec).max(1e-6);
            let alpha = ((t - pair[0].time_sec) / span).clamp(0.0, 1.0);
            return Some(
                pair[0]
                    .value
                    .normalize()
                    .slerp(pair[1].value.normalize(), alpha),
            );
        }
    }
    frames.last().map(|k| k.value.normalize())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluates_hierarchical_skeletal_animation() {
        let skeleton = Skeleton {
            name: "ArmRig".to_string(),
            joints: vec![
                Joint {
                    name: "Root".to_string(),
                    parent: None,
                    inverse_bind_matrix: Mat4::IDENTITY,
                    rest_translation: Vec3::ZERO,
                    rest_rotation: Quat::IDENTITY,
                    rest_scale: Vec3::ONE,
                },
                Joint {
                    name: "Forearm".to_string(),
                    parent: Some(0),
                    inverse_bind_matrix: Mat4::from_translation(Vec3::new(0.0, -2.0, 0.0)),
                    rest_translation: Vec3::new(0.0, 2.0, 0.0),
                    rest_rotation: Quat::IDENTITY,
                    rest_scale: Vec3::ONE,
                },
            ],
        };

        let clip = AnimationClip {
            name: "Lift".to_string(),
            duration_sec: 1.0,
            channels: vec![AnimationChannel {
                joint_index: 0,
                translations: vec![
                    Keyframe {
                        time_sec: 0.0,
                        value: Vec3::ZERO,
                    },
                    Keyframe {
                        time_sec: 1.0,
                        value: Vec3::new(0.0, 4.0, 0.0),
                    },
                ],
                rotations: Vec::new(),
                scales: Vec::new(),
            }],
        };

        let mats = skeleton.evaluate_skin_matrices(Some(&clip), 0.5);
        assert_eq!(mats.len(), 2);
        let root_pos = mats[0].transform_point3(Vec3::ZERO);
        let forearm_pos = mats[1].transform_point3(Vec3::new(0.0, 2.0, 0.0));
        assert!((root_pos - Vec3::new(0.0, 2.0, 0.0)).length() < 1e-4);
        assert!((forearm_pos - Vec3::new(0.0, 4.0, 0.0)).length() < 1e-4);
    }
}
