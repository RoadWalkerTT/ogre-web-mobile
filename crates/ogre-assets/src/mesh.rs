use bytemuck::{Pod, Zeroable};

/// Standardized interleaved vertex layout consumed by `ogre-render` (56 bytes).
/// Non-skinned meshes set `weights = [0.0; 4]` so vertex shaders bypass skinning cleanly.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    pub joints: [u16; 4],
    pub weights: [f32; 4],
}

impl Vertex {
    pub const fn new(position: [f32; 3], normal: [f32; 3], uv: [f32; 2]) -> Self {
        Self {
            position,
            normal,
            uv,
            joints: [0; 4],
            weights: [0.0; 4],
        }
    }

    pub const fn skinned(
        position: [f32; 3],
        normal: [f32; 3],
        uv: [f32; 2],
        joints: [u16; 4],
        weights: [f32; 4],
    ) -> Self {
        Self {
            position,
            normal,
            uv,
            joints,
            weights,
        }
    }
}

/// Per-vertex morph target (blend shape) displacement deltas.
#[derive(Debug, Clone)]
pub struct MorphTarget {
    pub name: String,
    pub position_deltas: Vec<[f32; 3]>,
    pub normal_deltas: Vec<[f32; 3]>,
}

#[derive(Debug, Clone)]
pub struct MeshData {
    pub name: String,
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub morph_targets: Vec<MorphTarget>,
    /// Optional per-vertex glTF `TANGENT` attributes (`[tx, ty, tz, handedness]`, aligned with `vertices`).
    /// Empty when the source mesh relies on screen-space derivative TBN.
    pub tangents: Vec<[f32; 4]>,
}

impl MeshData {
    /// Generates a unit cube centered at the origin for MVP rendering and testing.
    pub fn unit_cube(name: impl Into<String>) -> Self {
        let vertices = vec![
            // Front (+Z)
            Vertex::new([-0.5, -0.5, 0.5], [0.0, 0.0, 1.0], [0.0, 1.0]),
            Vertex::new([0.5, -0.5, 0.5], [0.0, 0.0, 1.0], [1.0, 1.0]),
            Vertex::new([0.5, 0.5, 0.5], [0.0, 0.0, 1.0], [1.0, 0.0]),
            Vertex::new([-0.5, 0.5, 0.5], [0.0, 0.0, 1.0], [0.0, 0.0]),
            // Back (-Z)
            Vertex::new([0.5, -0.5, -0.5], [0.0, 0.0, -1.0], [0.0, 1.0]),
            Vertex::new([-0.5, -0.5, -0.5], [0.0, 0.0, -1.0], [1.0, 1.0]),
            Vertex::new([-0.5, 0.5, -0.5], [0.0, 0.0, -1.0], [1.0, 0.0]),
            Vertex::new([0.5, 0.5, -0.5], [0.0, 0.0, -1.0], [0.0, 0.0]),
            // Top (+Y)
            Vertex::new([-0.5, 0.5, 0.5], [0.0, 1.0, 0.0], [0.0, 1.0]),
            Vertex::new([0.5, 0.5, 0.5], [0.0, 1.0, 0.0], [1.0, 1.0]),
            Vertex::new([0.5, 0.5, -0.5], [0.0, 1.0, 0.0], [1.0, 0.0]),
            Vertex::new([-0.5, 0.5, -0.5], [0.0, 1.0, 0.0], [0.0, 0.0]),
            // Bottom (-Y)
            Vertex::new([-0.5, -0.5, -0.5], [0.0, -1.0, 0.0], [0.0, 1.0]),
            Vertex::new([0.5, -0.5, -0.5], [0.0, -1.0, 0.0], [1.0, 1.0]),
            Vertex::new([0.5, -0.5, 0.5], [0.0, -1.0, 0.0], [1.0, 0.0]),
            Vertex::new([-0.5, -0.5, 0.5], [0.0, -1.0, 0.0], [0.0, 0.0]),
            // Right (+X)
            Vertex::new([0.5, -0.5, 0.5], [1.0, 0.0, 0.0], [0.0, 1.0]),
            Vertex::new([0.5, -0.5, -0.5], [1.0, 0.0, 0.0], [1.0, 1.0]),
            Vertex::new([0.5, 0.5, -0.5], [1.0, 0.0, 0.0], [1.0, 0.0]),
            Vertex::new([0.5, 0.5, 0.5], [1.0, 0.0, 0.0], [0.0, 0.0]),
            // Left (-X)
            Vertex::new([-0.5, -0.5, -0.5], [-1.0, 0.0, 0.0], [0.0, 1.0]),
            Vertex::new([-0.5, -0.5, 0.5], [-1.0, 0.0, 0.0], [1.0, 1.0]),
            Vertex::new([-0.5, 0.5, 0.5], [-1.0, 0.0, 0.0], [1.0, 0.0]),
            Vertex::new([-0.5, 0.5, -0.5], [-1.0, 0.0, 0.0], [0.0, 0.0]),
        ];

        let mut indices = Vec::with_capacity(36);
        for face in 0..6u32 {
            let base = face * 4;
            indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        }

        Self {
            name: name.into(),
            vertices,
            indices,
            morph_targets: Vec::new(),
            tangents: Vec::new(),
        }
    }

    /// Generates a unit cube equipped with a radial `"Bulge"` morph target for blend-shape testing.
    pub fn morphed_cube(name: impl Into<String>) -> Self {
        let mut mesh = Self::unit_cube(name);
        let position_deltas: Vec<[f32; 3]> = mesh
            .vertices
            .iter()
            .map(|v| {
                let len = (v.position[0] * v.position[0]
                    + v.position[1] * v.position[1]
                    + v.position[2] * v.position[2])
                    .sqrt()
                    .max(1e-5);
                let scale = 0.35 / len;
                [
                    v.position[0] * scale,
                    v.position[1] * scale,
                    v.position[2] * scale,
                ]
            })
            .collect();
        let normal_deltas = vec![[0.0; 3]; mesh.vertices.len()];
        mesh.morph_targets.push(MorphTarget {
            name: "Bulge".to_string(),
            position_deltas,
            normal_deltas,
        });
        mesh
    }

    /// Evaluates weighted morph target blend shapes into a GPU-uploadable [`MeshData`].
    pub fn evaluate_morphed(&self, weights: &[f32]) -> Self {
        Self {
            vertices: self.morphed_vertices(weights),
            indices: self.indices.clone(),
            name: self.name.clone(),
            morph_targets: self.morph_targets.clone(),
            tangents: self.tangents.clone(),
        }
    }

    /// Deform without duplicating index data or target arrays.
    pub fn morphed_vertices(&self, weights: &[f32]) -> Vec<Vertex> {
        if self.morph_targets.is_empty() || weights.is_empty() {
            return self.vertices.clone();
        }
        let mut out = self.vertices.clone();
        for (target, &weight) in self.morph_targets.iter().zip(weights.iter()) {
            if !weight.is_finite() || weight.abs() < 1e-6 {
                continue;
            }
            for (i, v) in out.iter_mut().enumerate() {
                if let Some(dp) = target.position_deltas.get(i) {
                    v.position[0] += dp[0] * weight;
                    v.position[1] += dp[1] * weight;
                    v.position[2] += dp[2] * weight;
                }
                if let Some(dn) = target.normal_deltas.get(i) {
                    v.normal[0] += dn[0] * weight;
                    v.normal[1] += dn[1] * weight;
                    v.normal[2] += dn[2] * weight;
                }
            }
        }
        for v in &mut out {
            let len =
                (v.normal[0] * v.normal[0] + v.normal[1] * v.normal[1] + v.normal[2] * v.normal[2])
                    .sqrt();
            if len > 1e-6 {
                v.normal[0] /= len;
                v.normal[1] /= len;
                v.normal[2] /= len;
            }
        }
        out
    }

    /// Generates an articulated 3-joint skinned column (`y in [0.0, 2.4]`) for GPU skinning verification.
    pub fn skinned_beam(name: impl Into<String>, segments: u32) -> Self {
        let segs = segments.max(4);
        let half_w = 0.24_f32;
        let height = 2.4_f32;
        let mut vertices = Vec::new();
        let mut indices = Vec::new();

        let faces: [([f32; 3], [f32; 3], [f32; 3]); 4] = [
            (
                [-half_w, 0.0, half_w],
                [half_w, 0.0, half_w],
                [0.0, 0.0, 1.0],
            ),
            (
                [half_w, 0.0, half_w],
                [half_w, 0.0, -half_w],
                [1.0, 0.0, 0.0],
            ),
            (
                [half_w, 0.0, -half_w],
                [-half_w, 0.0, -half_w],
                [0.0, 0.0, -1.0],
            ),
            (
                [-half_w, 0.0, -half_w],
                [-half_w, 0.0, half_w],
                [-1.0, 0.0, 0.0],
            ),
        ];

        let compute_skin = |t: f32| -> ([u16; 4], [f32; 4]) {
            if t <= 0.5 {
                let b = (t * 2.0).clamp(0.0, 1.0);
                ([0, 1, 0, 0], [1.0 - b, b, 0.0, 0.0])
            } else {
                let b = ((t - 0.5) * 2.0).clamp(0.0, 1.0);
                ([1, 2, 0, 0], [1.0 - b, b, 0.0, 0.0])
            }
        };

        for (p0, p1, normal) in faces {
            for s in 0..segs {
                let t0 = (s as f32) / (segs as f32);
                let t1 = ((s + 1) as f32) / (segs as f32);
                let y0 = t0 * height;
                let y1 = t1 * height;
                let (j0, w0) = compute_skin(t0);
                let (j1, w1) = compute_skin(t1);
                let base = vertices.len() as u32;
                vertices.push(Vertex::skinned(
                    [p0[0], y0, p0[2]],
                    normal,
                    [0.0, t0],
                    j0,
                    w0,
                ));
                vertices.push(Vertex::skinned(
                    [p1[0], y0, p1[2]],
                    normal,
                    [1.0, t0],
                    j0,
                    w0,
                ));
                vertices.push(Vertex::skinned(
                    [p1[0], y1, p1[2]],
                    normal,
                    [1.0, t1],
                    j1,
                    w1,
                ));
                vertices.push(Vertex::skinned(
                    [p0[0], y1, p0[2]],
                    normal,
                    [0.0, t1],
                    j1,
                    w1,
                ));
                indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
            }
        }

        // Top cap weighted 100% to tip joint (2)
        let top_base = vertices.len() as u32;
        let top_j = [2, 0, 0, 0];
        let top_w = [1.0, 0.0, 0.0, 0.0];
        vertices.push(Vertex::skinned(
            [-half_w, height, half_w],
            [0.0, 1.0, 0.0],
            [0.0, 1.0],
            top_j,
            top_w,
        ));
        vertices.push(Vertex::skinned(
            [half_w, height, half_w],
            [0.0, 1.0, 0.0],
            [1.0, 1.0],
            top_j,
            top_w,
        ));
        vertices.push(Vertex::skinned(
            [half_w, height, -half_w],
            [0.0, 1.0, 0.0],
            [1.0, 0.0],
            top_j,
            top_w,
        ));
        vertices.push(Vertex::skinned(
            [-half_w, height, -half_w],
            [0.0, 1.0, 0.0],
            [0.0, 0.0],
            top_j,
            top_w,
        ));
        indices.extend_from_slice(&[
            top_base,
            top_base + 1,
            top_base + 2,
            top_base,
            top_base + 2,
            top_base + 3,
        ]);

        Self {
            name: name.into(),
            vertices,
            indices,
            morph_targets: Vec::new(),
            tangents: Vec::new(),
        }
    }
}
