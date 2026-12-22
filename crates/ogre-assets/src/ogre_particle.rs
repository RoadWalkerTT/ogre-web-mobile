use crate::error::AssetError;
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
pub fn parse_ogre_particle_script(source: &str) -> Result<Vec<ParticleSystemDef>, AssetError> {
    let mut systems = Vec::new();
    let mut current: Option<ParticleSystemDef> = None;
    let mut depth: usize = 0;

    for (idx, raw_line) in source.lines().enumerate() {
        let line_no = idx + 1;
        let line = raw_line.split("//").next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("particle_system ") {
            let name = rest.trim_end_matches('{').trim().to_string();
            if name.is_empty() {
                return Err(AssetError::OgreMaterialParse {
                    line: line_no,
                    message: "particle_system missing name".to_string(),
                });
            }
            current = Some(ParticleSystemDef {
                name,
                ..ParticleSystemDef::default()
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
                if let Some(sys) = current.take() {
                    systems.push(sys);
                }
            }
            continue;
        }

        let opens = line.matches('{').count();
        let closes = line.matches('}').count();
        if let Some(sys) = current.as_mut() {
            let cleaned = line.trim_end_matches('{').trim();
            let tokens: Vec<&str> = cleaned.split_whitespace().collect();
            if tokens.len() >= 2 {
                match tokens[0] {
                    "quota" => {
                        if let Ok(q) = tokens[1].parse::<usize>() {
                            sys.quota = q.clamp(1, 10_000);
                        }
                    }
                    "particle_width" | "particle_height" => {
                        if let Ok(v) = tokens[1].parse::<f32>() {
                            sys.particle_size = v.max(0.01);
                        }
                    }
                    "emission_rate" => {
                        if let Ok(v) = tokens[1].parse::<f32>() {
                            sys.emission_rate = v.max(0.0);
                        }
                    }
                    "time_to_live" => {
                        if let Ok(v) = tokens[1].parse::<f32>() {
                            sys.time_to_live = v.max(0.05);
                        }
                    }
                    "velocity" => {
                        if let Ok(v) = tokens[1].parse::<f32>() {
                            sys.velocity = v;
                        }
                    }
                    "angle" => {
                        if let Ok(deg) = tokens[1].parse::<f32>() {
                            sys.spread_angle_rad = deg.to_radians();
                        }
                    }
                    "direction" if tokens.len() >= 4 => {
                        if let (Ok(x), Ok(y), Ok(z)) = (
                            tokens[1].parse::<f32>(),
                            tokens[2].parse::<f32>(),
                            tokens[3].parse::<f32>(),
                        ) {
                            let d = Vec3::new(x, y, z).normalize_or_zero();
                            if d.length_squared() > 1e-4 {
                                sys.direction = d;
                            }
                        }
                    }
                    "force_vector" if tokens.len() >= 4 => {
                        if let (Ok(x), Ok(y), Ok(z)) = (
                            tokens[1].parse::<f32>(),
                            tokens[2].parse::<f32>(),
                            tokens[3].parse::<f32>(),
                        ) {
                            sys.force_vector = Vec3::new(x, y, z);
                        }
                    }
                    "colour" if tokens.len() >= 4 => {
                        if let (Ok(r), Ok(g), Ok(b)) = (
                            tokens[1].parse::<f32>(),
                            tokens[2].parse::<f32>(),
                            tokens[3].parse::<f32>(),
                        ) {
                            let a = tokens
                                .get(4)
                                .and_then(|s| s.parse::<f32>().ok())
                                .unwrap_or(1.0);
                            sys.color = [r, g, b, a];
                        }
                    }
                    _ => {}
                }
            }
        }
        depth = depth.saturating_add(opens).saturating_sub(closes);
        if depth == 0 {
            if let Some(sys) = current.take() {
                systems.push(sys);
            }
        }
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
}
