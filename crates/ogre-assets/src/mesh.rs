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

#[derive(Debug, Clone)]
pub struct MeshData {
    pub name: String,
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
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
        }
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
        }
    }
}
