use glam::{Mat4, Quat, Vec3};
use std::collections::HashMap;

/// Maximum number of GPU skinning joint matrices supported per skeleton palette
/// (`64 * 64 = 4096 bytes`, WebGL 2 UBO compliant; asserted equal to `ogre_render::uniforms::MAX_SKIN_JOINTS`).
pub const MAX_GPU_SKIN_JOINTS: usize = 64;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InterpolationMode {
    #[default]
    Linear,
    Step,
}

#[derive(Debug, Clone, Default)]
pub struct AnimationChannel {
    pub joint_index: usize,
    pub translations: Vec<Keyframe<Vec3>>,
    pub rotations: Vec<Keyframe<Quat>>,
    pub scales: Vec<Keyframe<Vec3>>,
    pub translation_interpolation: InterpolationMode,
    pub rotation_interpolation: InterpolationMode,
    pub scale_interpolation: InterpolationMode,
}

#[derive(Debug, Clone)]
pub struct AnimationClip {
    pub name: String,
    pub duration_sec: f32,
    pub channels: Vec<AnimationChannel>,
}

/// Sparse per-skeleton animation clip table preserving stable 1-to-1 global clip slot indices
/// without allocating `O(skins * clips)` dense no-op entries for unaffected skins.
#[derive(Debug, Clone, Default)]
pub struct SkinAnimationTable {
    slot_count: usize,
    clips_by_slot: HashMap<usize, AnimationClip>,
}

impl SkinAnimationTable {
    pub fn new(slot_count: usize) -> Self {
        Self {
            slot_count,
            clips_by_slot: HashMap::new(),
        }
    }

    pub fn from_dense(clips: Vec<AnimationClip>) -> Self {
        let slot_count = clips.len();
        let mut clips_by_slot = HashMap::with_capacity(slot_count);
        for (slot, clip) in clips.into_iter().enumerate() {
            clips_by_slot.insert(slot, clip);
        }
        Self {
            slot_count,
            clips_by_slot,
        }
    }

    pub fn insert(&mut self, slot: usize, clip: AnimationClip) {
        if slot >= self.slot_count {
            self.slot_count = slot + 1;
        }
        self.clips_by_slot.insert(slot, clip);
    }

    pub fn get(&self, slot: usize) -> Option<&AnimationClip> {
        self.clips_by_slot.get(&slot)
    }

    pub const fn slot_count(&self) -> usize {
        self.slot_count
    }

    pub fn active_clip_count(&self) -> usize {
        self.clips_by_slot.len()
    }

    pub const fn is_empty(&self) -> bool {
        self.slot_count == 0
    }

    /// Returns an accurate estimate of heap + struct bytes retained by this sparse animation table.
    pub fn estimated_bytes(&self) -> usize {
        let mut total = std::mem::size_of::<Self>();
        for clip in self.clips_by_slot.values() {
            total = total
                .saturating_add(std::mem::size_of::<AnimationClip>())
                .saturating_add(clip.name.len());
            for ch in &clip.channels {
                total = total
                    .saturating_add(std::mem::size_of::<AnimationChannel>())
                    .saturating_add(
                        ch.translations
                            .len()
                            .saturating_mul(std::mem::size_of::<Keyframe<Vec3>>()),
                    )
                    .saturating_add(
                        ch.rotations
                            .len()
                            .saturating_mul(std::mem::size_of::<Keyframe<Quat>>()),
                    )
                    .saturating_add(
                        ch.scales
                            .len()
                            .saturating_mul(std::mem::size_of::<Keyframe<Vec3>>()),
                    );
            }
        }
        total
    }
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
                if let Some(v) = sample_vec3(&ch.translations, t, ch.translation_interpolation) {
                    translations[ch.joint_index] = v;
                }
                if let Some(q) = sample_quat(&ch.rotations, t, ch.rotation_interpolation) {
                    rotations[ch.joint_index] = q;
                }
                if let Some(s) = sample_vec3(&ch.scales, t, ch.scale_interpolation) {
                    scales[ch.joint_index] = s;
                }
            }
        }

        let mut globals = vec![Mat4::IDENTITY; count];
        let mut visit_state = vec![0u8; count];
        for i in 0..count {
            resolve_joint_global(
                i,
                &self.joints,
                &translations,
                &rotations,
                &scales,
                &mut globals,
                &mut visit_state,
            );
        }

        globals
            .into_iter()
            .zip(self.joints.iter())
            .map(|(global, joint)| global * joint.inverse_bind_matrix)
            .collect()
    }

    /// Evaluates blended skinning matrices across two clips (`0.0 = clip_a`, `1.0 = clip_b`).
    pub fn evaluate_blended_skin_matrices(
        &self,
        clip_a: Option<&AnimationClip>,
        time_a: f32,
        clip_b: Option<&AnimationClip>,
        time_b: f32,
        blend: f32,
    ) -> Vec<Mat4> {
        let count = self.joints.len();
        if count == 0 {
            return Vec::new();
        }
        let alpha = blend.clamp(0.0, 1.0);
        if alpha <= 1e-5 || clip_b.is_none() {
            return self.evaluate_skin_matrices(clip_a, time_a);
        }
        if alpha >= 1.0 - 1e-5 {
            return self.evaluate_skin_matrices(clip_b, time_b);
        }

        let (ta, ra, sa) = sample_pose(self, clip_a, time_a);
        let (tb, rb, sb) = sample_pose(self, clip_b, time_b);

        let translations: Vec<Vec3> = ta
            .into_iter()
            .zip(tb)
            .map(|(a, b)| a.lerp(b, alpha))
            .collect();
        let rotations: Vec<Quat> = ra
            .into_iter()
            .zip(rb)
            .map(|(a, b)| a.normalize().slerp(b.normalize(), alpha))
            .collect();
        let scales: Vec<Vec3> = sa
            .into_iter()
            .zip(sb)
            .map(|(a, b)| a.lerp(b, alpha))
            .collect();

        let mut globals = vec![Mat4::IDENTITY; count];
        let mut visit_state = vec![0u8; count];
        for i in 0..count {
            resolve_joint_global(
                i,
                &self.joints,
                &translations,
                &rotations,
                &scales,
                &mut globals,
                &mut visit_state,
            );
        }

        globals
            .into_iter()
            .zip(self.joints.iter())
            .map(|(global, joint)| global * joint.inverse_bind_matrix)
            .collect()
    }

    /// Creates a 3-joint procedural rig (`y = 0.0, 1.2, 2.4`) paired with `Wave` and `Twist` clips
    /// matching [`crate::MeshData::skinned_beam`].
    pub fn procedural_wave_rig() -> (Self, Vec<AnimationClip>) {
        let skeleton = Self {
            name: "WaveBeamRig".to_string(),
            joints: vec![
                Joint {
                    name: "BaseJoint".to_string(),
                    parent: None,
                    inverse_bind_matrix: Mat4::IDENTITY,
                    rest_translation: Vec3::ZERO,
                    rest_rotation: Quat::IDENTITY,
                    rest_scale: Vec3::ONE,
                },
                Joint {
                    name: "MidJoint".to_string(),
                    parent: Some(0),
                    inverse_bind_matrix: Mat4::from_translation(Vec3::new(0.0, -1.2, 0.0)),
                    rest_translation: Vec3::new(0.0, 1.2, 0.0),
                    rest_rotation: Quat::IDENTITY,
                    rest_scale: Vec3::ONE,
                },
                Joint {
                    name: "TipJoint".to_string(),
                    parent: Some(1),
                    inverse_bind_matrix: Mat4::from_translation(Vec3::new(0.0, -2.4, 0.0)),
                    rest_translation: Vec3::new(0.0, 1.2, 0.0),
                    rest_rotation: Quat::IDENTITY,
                    rest_scale: Vec3::ONE,
                },
            ],
        };

        let wave_clip = AnimationClip {
            name: "Wave".to_string(),
            duration_sec: 2.0,
            channels: vec![
                AnimationChannel {
                    joint_index: 1,
                    rotations: vec![
                        Keyframe {
                            time_sec: 0.0,
                            value: Quat::from_rotation_z(-0.45),
                        },
                        Keyframe {
                            time_sec: 1.0,
                            value: Quat::from_rotation_z(0.45),
                        },
                        Keyframe {
                            time_sec: 2.0,
                            value: Quat::from_rotation_z(-0.45),
                        },
                    ],
                    ..AnimationChannel::default()
                },
                AnimationChannel {
                    joint_index: 2,
                    rotations: vec![
                        Keyframe {
                            time_sec: 0.0,
                            value: Quat::from_rotation_z(-0.55),
                        },
                        Keyframe {
                            time_sec: 1.0,
                            value: Quat::from_rotation_z(0.55),
                        },
                        Keyframe {
                            time_sec: 2.0,
                            value: Quat::from_rotation_z(-0.55),
                        },
                    ],
                    ..AnimationChannel::default()
                },
            ],
        };

        let twist_clip = AnimationClip {
            name: "Twist".to_string(),
            duration_sec: 2.0,
            channels: vec![
                AnimationChannel {
                    joint_index: 1,
                    rotations: vec![
                        Keyframe {
                            time_sec: 0.0,
                            value: Quat::from_rotation_y(-0.8),
                        },
                        Keyframe {
                            time_sec: 1.0,
                            value: Quat::from_rotation_y(0.8),
                        },
                        Keyframe {
                            time_sec: 2.0,
                            value: Quat::from_rotation_y(-0.8),
                        },
                    ],
                    ..AnimationChannel::default()
                },
                AnimationChannel {
                    joint_index: 2,
                    rotations: vec![
                        Keyframe {
                            time_sec: 0.0,
                            value: Quat::from_rotation_x(-0.4),
                        },
                        Keyframe {
                            time_sec: 1.0,
                            value: Quat::from_rotation_x(0.4),
                        },
                        Keyframe {
                            time_sec: 2.0,
                            value: Quat::from_rotation_x(-0.4),
                        },
                    ],
                    ..AnimationChannel::default()
                },
            ],
        };

        (skeleton, vec![wave_clip, twist_clip])
    }
}

/// Runtime skeletal animation controller supporting looping playback, speed control, and cross-fade blending.
#[derive(Debug, Clone)]
pub struct AnimationPlayer {
    pub active_clip: usize,
    pub active_time: f32,
    pub playing: bool,
    pub looping: bool,
    pub speed: f32,
    blend_from_clip: Option<usize>,
    blend_from_time: f32,
    blend_elapsed: f32,
    blend_duration: f32,
}

impl Default for AnimationPlayer {
    fn default() -> Self {
        Self {
            active_clip: 0,
            active_time: 0.0,
            playing: true,
            looping: true,
            speed: 1.0,
            blend_from_clip: None,
            blend_from_time: 0.0,
            blend_elapsed: 0.0,
            blend_duration: 0.0,
        }
    }
}

impl AnimationPlayer {
    pub fn play(&mut self, clip_index: usize, looping: bool) {
        self.active_clip = clip_index;
        self.active_time = 0.0;
        self.looping = looping;
        self.playing = true;
        self.blend_from_clip = None;
    }

    /// Set the current clip time independently of speed, blend history and the previous frame.
    /// Seeking cancels any pending cross-fade and preserves the playing/paused state.
    pub fn seek(&mut self, time_sec: f32) -> bool {
        if !time_sec.is_finite() || time_sec < 0.0 {
            return false;
        }
        self.active_time = time_sec;
        self.blend_from_clip = None;
        true
    }

    pub fn pause(&mut self) {
        self.playing = false;
    }

    pub fn resume(&mut self) {
        self.playing = true;
    }

    pub fn set_speed(&mut self, speed: f32) {
        self.speed = speed.clamp(0.0, 10.0);
    }

    /// Initiates a smooth cross-fade from the current clip to `target_clip` over `duration_sec`.
    pub fn blend_to(&mut self, target_clip: usize, duration_sec: f32) {
        if target_clip == self.active_clip {
            return;
        }
        if duration_sec <= 1e-4 {
            self.play(target_clip, self.looping);
            return;
        }
        self.blend_from_clip = Some(self.active_clip);
        self.blend_from_time = self.active_time;
        self.active_clip = target_clip;
        self.active_time = 0.0;
        self.blend_elapsed = 0.0;
        self.blend_duration = duration_sec;
        self.playing = true;
    }

    pub fn advance(&mut self, dt_sec: f32, clips: &[AnimationClip]) {
        if !self.playing || dt_sec <= 0.0 {
            return;
        }
        let step = dt_sec * self.speed;
        self.active_time += step;
        if let Some(clip) = clips.get(self.active_clip) {
            if !self.looping && clip.duration_sec > 0.0 && self.active_time >= clip.duration_sec {
                self.active_time = clip.duration_sec;
                self.playing = false;
            }
        }
        if self.blend_from_clip.is_some() {
            self.blend_from_time += step;
            self.blend_elapsed += dt_sec;
            if self.blend_elapsed >= self.blend_duration {
                self.blend_from_clip = None;
            }
        }
    }

    pub fn evaluate_skin_matrices(
        &self,
        skeleton: &Skeleton,
        clips: &[AnimationClip],
    ) -> Vec<Mat4> {
        let target = clips.get(self.active_clip);
        if let Some(from_idx) = self.blend_from_clip {
            let from_clip = clips.get(from_idx);
            let alpha = (self.blend_elapsed / self.blend_duration.max(1e-5)).clamp(0.0, 1.0);
            skeleton.evaluate_blended_skin_matrices(
                from_clip,
                self.blend_from_time,
                target,
                self.active_time,
                alpha,
            )
        } else {
            skeleton.evaluate_skin_matrices(target, self.active_time)
        }
    }

    /// Advances playback against a sparse [`SkinAnimationTable`] (unaffected clip slots evaluate
    /// cleanly as no-op rest poses).
    pub fn advance_sparse(&mut self, dt_sec: f32, table: &SkinAnimationTable) {
        if !self.playing || dt_sec <= 0.0 {
            return;
        }
        let step = dt_sec * self.speed;
        self.active_time += step;
        if let Some(clip) = table.get(self.active_clip) {
            if !self.looping && clip.duration_sec > 0.0 && self.active_time >= clip.duration_sec {
                self.active_time = clip.duration_sec;
                self.playing = false;
            }
        }
        if self.blend_from_clip.is_some() {
            self.blend_from_time += step;
            self.blend_elapsed += dt_sec;
            if self.blend_elapsed >= self.blend_duration {
                self.blend_from_clip = None;
            }
        }
    }

    /// Evaluates skinning matrices against a sparse [`SkinAnimationTable`].
    pub fn evaluate_skin_matrices_sparse(
        &self,
        skeleton: &Skeleton,
        table: &SkinAnimationTable,
    ) -> Vec<Mat4> {
        let target = table.get(self.active_clip);
        if let Some(from_idx) = self.blend_from_clip {
            let from_clip = table.get(from_idx);
            let alpha = (self.blend_elapsed / self.blend_duration.max(1e-5)).clamp(0.0, 1.0);
            skeleton.evaluate_blended_skin_matrices(
                from_clip,
                self.blend_from_time,
                target,
                self.active_time,
                alpha,
            )
        } else {
            skeleton.evaluate_skin_matrices(target, self.active_time)
        }
    }
}

fn sample_pose(
    skeleton: &Skeleton,
    clip: Option<&AnimationClip>,
    time_sec: f32,
) -> (Vec<Vec3>, Vec<Quat>, Vec<Vec3>) {
    let count = skeleton.joints.len();
    let mut translations: Vec<Vec3> = skeleton.joints.iter().map(|j| j.rest_translation).collect();
    let mut rotations: Vec<Quat> = skeleton.joints.iter().map(|j| j.rest_rotation).collect();
    let mut scales: Vec<Vec3> = skeleton.joints.iter().map(|j| j.rest_scale).collect();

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
            if let Some(v) = sample_vec3(&ch.translations, t, ch.translation_interpolation) {
                translations[ch.joint_index] = v;
            }
            if let Some(q) = sample_quat(&ch.rotations, t, ch.rotation_interpolation) {
                rotations[ch.joint_index] = q;
            }
            if let Some(s) = sample_vec3(&ch.scales, t, ch.scale_interpolation) {
                scales[ch.joint_index] = s;
            }
        }
    }

    (translations, rotations, scales)
}

fn resolve_joint_global(
    idx: usize,
    joints: &[Joint],
    t: &[Vec3],
    r: &[Quat],
    s: &[Vec3],
    globals: &mut [Mat4],
    visit_state: &mut [u8],
) {
    // 0 = unvisited, 1 = visiting (cycle guard), 2 = resolved.
    // Iterative ancestor walk avoids stack overflow on deep rigs while breaking cycles cleanly.
    if visit_state[idx] != 0 {
        return;
    }
    let mut chain = Vec::new();
    let mut cur = idx;
    loop {
        visit_state[cur] = 1;
        chain.push(cur);
        match joints[cur].parent {
            Some(p) if p < joints.len() && p != cur && visit_state[p] == 0 => {
                cur = p;
            }
            _ => break,
        }
    }
    for j in chain.into_iter().rev() {
        let parent_mat = match joints[j].parent {
            Some(p) if p < joints.len() && p != j && visit_state[p] == 2 => globals[p],
            _ => Mat4::IDENTITY,
        };
        let local = Mat4::from_scale_rotation_translation(s[j], r[j].normalize(), t[j]);
        globals[j] = parent_mat * local;
        visit_state[j] = 2;
    }
}

fn sample_vec3(frames: &[Keyframe<Vec3>], t: f32, mode: InterpolationMode) -> Option<Vec3> {
    if frames.is_empty() {
        return None;
    }
    if frames.len() == 1 || t <= frames[0].time_sec {
        return Some(frames[0].value);
    }
    for pair in frames.windows(2) {
        if t < pair[1].time_sec {
            if mode == InterpolationMode::Step {
                return Some(pair[0].value);
            }
            let span = (pair[1].time_sec - pair[0].time_sec).max(1e-6);
            let alpha = ((t - pair[0].time_sec) / span).clamp(0.0, 1.0);
            return Some(pair[0].value.lerp(pair[1].value, alpha));
        }
        if (t - pair[1].time_sec).abs() <= 1e-6 {
            return Some(pair[1].value);
        }
    }
    frames.last().map(|k| k.value)
}

fn sample_quat(frames: &[Keyframe<Quat>], t: f32, mode: InterpolationMode) -> Option<Quat> {
    if frames.is_empty() {
        return None;
    }
    if frames.len() == 1 || t <= frames[0].time_sec {
        return Some(frames[0].value.normalize());
    }
    for pair in frames.windows(2) {
        if t < pair[1].time_sec {
            if mode == InterpolationMode::Step {
                return Some(pair[0].value.normalize());
            }
            let span = (pair[1].time_sec - pair[0].time_sec).max(1e-6);
            let alpha = ((t - pair[0].time_sec) / span).clamp(0.0, 1.0);
            return Some(
                pair[0]
                    .value
                    .normalize()
                    .slerp(pair[1].value.normalize(), alpha),
            );
        }
        if (t - pair[1].time_sec).abs() <= 1e-6 {
            return Some(pair[1].value.normalize());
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
                ..AnimationChannel::default()
            }],
        };

        let mats = skeleton.evaluate_skin_matrices(Some(&clip), 0.5);
        assert_eq!(mats.len(), 2);
        let root_pos = mats[0].transform_point3(Vec3::ZERO);
        let forearm_pos = mats[1].transform_point3(Vec3::new(0.0, 2.0, 0.0));
        assert!((root_pos - Vec3::new(0.0, 2.0, 0.0)).length() < 1e-4);
        assert!((forearm_pos - Vec3::new(0.0, 4.0, 0.0)).length() < 1e-4);
    }

    #[test]
    fn animation_player_blends_between_procedural_clips() {
        let (skeleton, clips) = Skeleton::procedural_wave_rig();
        let mut player = AnimationPlayer::default();
        player.play(0, true);
        player.advance(0.5, &clips);
        let mats_a = player.evaluate_skin_matrices(&skeleton, &clips);
        assert_eq!(mats_a.len(), 3);

        player.blend_to(1, 0.5);
        player.advance(0.25, &clips);
        let mats_blend = player.evaluate_skin_matrices(&skeleton, &clips);
        assert_eq!(mats_blend.len(), 3);
        // Tip joint should smoothly depart from identity during animation & blending
        let tip_moved = mats_blend[2].transform_point3(Vec3::new(0.0, 2.4, 0.0));
        assert!((tip_moved - Vec3::new(0.0, 2.4, 0.0)).length() > 0.05);
    }

    #[test]
    fn absolute_seek_repeats_the_pose_even_after_crossfade_and_pause() {
        let (skeleton, clips) = Skeleton::procedural_wave_rig();
        let table = SkinAnimationTable::from_dense(clips);
        let mut player = AnimationPlayer::default();
        player.blend_to(1, 2.0);
        player.set_speed(0.5);
        player.advance_sparse(0.1, &table);
        player.pause();
        assert!(player.seek(0.25));
        assert!(!player.playing);
        assert_eq!(player.active_time, 0.25);
        assert!(player.blend_from_clip.is_none());
        let pose_a = player.evaluate_skin_matrices_sparse(&skeleton, &table);
        assert!(player.seek(0.75));
        let pose_b = player.evaluate_skin_matrices_sparse(&skeleton, &table);
        assert_ne!(pose_a, pose_b);
        assert!(player.seek(0.25));
        for invalid in [-0.01, f32::INFINITY, f32::NAN] {
            assert!(!player.seek(invalid));
        }
        assert_eq!(
            pose_a,
            player.evaluate_skin_matrices_sparse(&skeleton, &table)
        );
        player.resume();
        player.advance_sparse(1.0, &table);
        assert_eq!(
            pose_b,
            player.evaluate_skin_matrices_sparse(&skeleton, &table)
        );
    }

    #[test]
    fn handles_cyclic_joint_hierarchy_without_stack_overflow() {
        let cyclic = Skeleton {
            name: "Cyclic".to_string(),
            joints: vec![
                Joint {
                    name: "A".to_string(),
                    parent: Some(1),
                    inverse_bind_matrix: Mat4::IDENTITY,
                    rest_translation: Vec3::X,
                    rest_rotation: Quat::IDENTITY,
                    rest_scale: Vec3::ONE,
                },
                Joint {
                    name: "B".to_string(),
                    parent: Some(0),
                    inverse_bind_matrix: Mat4::IDENTITY,
                    rest_translation: Vec3::Y,
                    rest_rotation: Quat::IDENTITY,
                    rest_scale: Vec3::ONE,
                },
            ],
        };
        let mats = cyclic.evaluate_skin_matrices(None, 0.0);
        assert_eq!(mats.len(), 2);
        assert!(mats[0].is_finite());
        assert!(mats[1].is_finite());
    }
}
