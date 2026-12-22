use crate::error::AssetError;
use crate::ogre_lexer::{tokenize_ogre_script, OgreTokenCursor, OgreTokenKind};
use glam::{Mat4, Quat, Vec3};

/// Parsed classic OGRE `.particle` system script definition.
#[derive(Debug, Clone)]
pub struct ParticleSystemDef {
    pub name: String,
    pub quota: usize,
    pub particle_size: f32,
    pub emission_rate: f32,
    pub time_to_live: f32,
    pub velocity: f32,
    pub direction: Vec3,
    pub spread_angle_rad: f32,
    pub force_vector: Vec3,
    pub color: [f32; 4],
}

impl Default for ParticleSystemDef {
    fn default() -> Self {
        Self {
            name: "DefaultParticles".to_string(),
            quota: 128,
            particle_size: 0.14,
            emission_rate: 24.0,
            time_to_live: 2.2,
            velocity: 2.4,
            direction: Vec3::Y,
            spread_angle_rad: 0.45,
            force_vector: Vec3::new(0.0, -2.5, 0.0),
            color: [1.0, 0.72, 0.25, 1.0],
        }
    }
}

/// Parses classic OGRE `.particle` script blocks (`particle_system`, `emitter`, `affector`).
/// Supports both classic multi-line scripts and compact single-line `{ ... }` blocks.
pub fn parse_ogre_particle_script(source: &str) -> Result<Vec<ParticleSystemDef>, AssetError> {
    let tokens = tokenize_ogre_script(source);
    let mut cursor = OgreTokenCursor::new(&tokens);
    let mut systems = Vec::new();
    let mut current: Option<ParticleSystemDef> = None;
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
                        message: "unexpected closing brace in particle script".to_string(),
                    });
                }
                depth -= 1;
                if depth == 0 {
                    if let Some(sys) = current.take() {
                        systems.push(sys);
                    }
                }
            }
            OgreTokenKind::Word(word) => match word.as_str() {
                "particle_system" if current.is_none() => {
                    let Some((name, _)) = cursor.next_word() else {
                        return Err(AssetError::OgreMaterialParse {
                            line: tok.line,
                            message: "particle_system missing name".to_string(),
                        });
                    };
                    current = Some(ParticleSystemDef {
                        name: name.to_string(),
                        ..ParticleSystemDef::default()
                    });
                }
                "emitter" | "affector" => {
                    // Consume optional emitter/affector type name before `{`.
                    let _ = cursor.next_word();
                }
                key => {
                    let Some(sys) = current.as_mut() else {
                        continue;
                    };
                    match key {
                        "quota" => {
                            if let Some((v, _)) = cursor.next_word() {
                                if let Ok(q) = v.parse::<usize>() {
                                    sys.quota = q.clamp(1, 10_000);
                                }
                            }
                        }
                        "particle_width" | "particle_height" => {
                            if let Some((v, _)) = cursor.next_word() {
                                if let Ok(sz) = v.parse::<f32>() {
                                    sys.particle_size = sz.max(0.01);
                                }
                            }
                        }
                        "emission_rate" => {
                            if let Some((v, _)) = cursor.next_word() {
                                if let Ok(rate) = v.parse::<f32>() {
                                    sys.emission_rate = rate.max(0.0);
                                }
                            }
                        }
                        "time_to_live" => {
                            if let Some((v, _)) = cursor.next_word() {
                                if let Ok(ttl) = v.parse::<f32>() {
                                    sys.time_to_live = ttl.max(0.05);
                                }
                            }
                        }
                        "velocity" => {
                            if let Some((v, _)) = cursor.next_word() {
                                if let Ok(vel) = v.parse::<f32>() {
                                    sys.velocity = vel;
                                }
                            }
                        }
                        "angle" => {
                            if let Some((v, _)) = cursor.next_word() {
                                if let Ok(deg) = v.parse::<f32>() {
                                    sys.spread_angle_rad = deg.to_radians();
                                }
                            }
                        }
                        "direction" => {
                            let nums = cursor.take_f32s(3);
                            if nums.len() == 3 {
                                let d = Vec3::new(nums[0], nums[1], nums[2]).normalize_or_zero();
                                if d.length_squared() > 1e-4 {
                                    sys.direction = d;
                                }
                            }
                        }
                        "force_vector" => {
                            let nums = cursor.take_f32s(3);
                            if nums.len() == 3 {
                                sys.force_vector = Vec3::new(nums[0], nums[1], nums[2]);
                            }
                        }
                        "colour" => {
                            let nums = cursor.take_f32s(4);
                            if nums.len() >= 3 {
                                sys.color =
                                    [nums[0], nums[1], nums[2], *nums.get(3).unwrap_or(&1.0)];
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
            message: "unclosed brace in particle script".to_string(),
        });
    }
    if systems.is_empty() {
        return Err(AssetError::OgreMaterialParse {
            line: 1,
            message: "no particle_system block found".to_string(),
        });
    }
    Ok(systems)
}

/// DOD Structure-of-Arrays particle simulator producing instanced world matrices for GPU rendering.
#[derive(Debug, Clone)]
pub struct ParticleSystem {
    pub def: ParticleSystemDef,
    pub origin: Vec3,
    positions: Vec<Vec3>,
    velocities: Vec<Vec3>,
    ages: Vec<f32>,
    emit_accumulator: f32,
    rng_state: u32,
}

impl ParticleSystem {
    pub fn new(def: ParticleSystemDef, origin: Vec3) -> Self {
        let cap = def.quota;
        Self {
            def,
            origin,
            positions: Vec::with_capacity(cap),
            velocities: Vec::with_capacity(cap),
            ages: Vec::with_capacity(cap),
            emit_accumulator: 0.0,
            rng_state: 0x9E37_79B9,
        }
    }

    fn next_unit_f32(&mut self) -> f32 {
        // Deterministic Xorshift32
        let mut x = self.rng_state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng_state = x;
        (x as f32) / (u32::MAX as f32)
    }

    pub fn step(&mut self, dt_sec: f32) {
        let dt = dt_sec.clamp(0.0, 0.1);
        if dt <= 0.0 {
            return;
        }

        // Integrate existing particles and swap-remove expired ones in O(1).
        let mut i = 0;
        while i < self.ages.len() {
            self.ages[i] += dt;
            if self.ages[i] >= self.def.time_to_live {
                self.ages.swap_remove(i);
                self.positions.swap_remove(i);
                self.velocities.swap_remove(i);
            } else {
                self.velocities[i] += self.def.force_vector * dt;
                self.positions[i] += self.velocities[i] * dt;
                i += 1;
            }
        }

        // Emit new particles up to quota.
        self.emit_accumulator += self.def.emission_rate * dt;
        let to_spawn = self.emit_accumulator.floor() as usize;
        self.emit_accumulator -= to_spawn as f32;

        for _ in 0..to_spawn {
            if self.ages.len() >= self.def.quota {
                break;
            }
            let r1 = (self.next_unit_f32() - 0.5) * 2.0 * self.def.spread_angle_rad;
            let r2 = (self.next_unit_f32() - 0.5) * 2.0 * self.def.spread_angle_rad;
            let dir = (self.def.direction + Vec3::new(r1, 0.0, r2)).normalize_or_zero();
            self.positions.push(self.origin);
            self.velocities.push(dir * self.def.velocity);
            self.ages.push(0.0);
        }
    }

    pub fn active_count(&self) -> usize {
        self.ages.len()
    }

    pub fn collect_instance_matrices(&self) -> Vec<Mat4> {
        self.positions
            .iter()
            .zip(self.ages.iter())
            .map(|(&pos, &age)| {
                let life_ratio = (1.0 - age / self.def.time_to_live).clamp(0.1, 1.0);
                let scale = Vec3::splat(self.def.particle_size * life_ratio);
                Mat4::from_scale_rotation_translation(scale, Quat::IDENTITY, pos)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ogre_particle_script_and_simulates_dod_particles() {
        let script = r#"
        particle_system Examples/Fountain {
            quota 50
            particle_width 0.2
            emitter Point {
                angle 20
                emission_rate 30
                time_to_live 1.0
                velocity 3.0
                direction 0 1 0
                colour 0.2 0.8 1.0 1.0
            }
            affector LinearForce {
                force_vector 0 -5 0
            }
        }
        "#;
        let defs = parse_ogre_particle_script(script).unwrap();
        assert_eq!(defs.len(), 1);
        assert_eq!(defs[0].name, "Examples/Fountain");
        assert_eq!(defs[0].quota, 50);

        let mut sim = ParticleSystem::new(defs[0].clone(), Vec3::ZERO);
        for _ in 0..10 {
            sim.step(0.05);
        }
        assert!(sim.active_count() >= 10);
        assert_eq!(sim.collect_instance_matrices().len(), sim.active_count());
    }

    #[test]
    fn parses_single_line_ogre_particle_script() {
        let defs = parse_ogre_particle_script(
            "particle_system InlineSparks { quota 32 emitter Point { emission_rate 40 time_to_live 1.0 velocity 2.5 } }",
        )
        .unwrap();
        assert_eq!(defs.len(), 1);
        assert_eq!(defs[0].name, "InlineSparks");
        assert_eq!(defs[0].quota, 32);
        assert!((defs[0].emission_rate - 40.0).abs() < 1e-4);
    }
}
