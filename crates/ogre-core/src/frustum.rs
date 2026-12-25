use crate::math::{Mat4, Vec3, Vec4};

/// Axis-Aligned Bounding Box in local or world space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}

impl Default for Aabb {
    fn default() -> Self {
        Self::unit_cube()
    }
}

impl Aabb {
    pub const fn new(min: Vec3, max: Vec3) -> Self {
        Self { min, max }
    }

    pub const fn unit_cube() -> Self {
        Self {
            min: Vec3::splat(-0.5),
            max: Vec3::splat(0.5),
        }
    }

    pub fn from_points(points: &[[f32; 3]]) -> Self {
        Self::from_positions(points.iter().copied())
    }

    /// Compute bounds directly from interleaved vertices without a second position buffer.
    pub fn from_positions(positions: impl IntoIterator<Item = [f32; 3]>) -> Self {
        let mut positions = positions.into_iter();
        let Some(first) = positions.next() else {
            return Self::unit_cube();
        };
        let mut min = Vec3::from_array(first);
        let mut max = min;
        for p in positions {
            let v = Vec3::from_array(p);
            min = min.min(v);
            max = max.max(v);
        }
        Self { min, max }
    }

    pub fn center(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }

    pub fn half_extents(&self) -> Vec3 {
        (self.max - self.min) * 0.5
    }

    /// Computes a conservative world-space AABB from a local AABB and world transform matrix.
    pub fn transform(&self, matrix: Mat4) -> Self {
        let center = matrix.transform_point3(self.center());
        let extents = self.half_extents();

        let rx = matrix.x_axis.truncate().abs();
        let ry = matrix.y_axis.truncate().abs();
        let rz = matrix.z_axis.truncate().abs();

        let world_extents = Vec3::new(
            rx.x * extents.x + ry.x * extents.y + rz.x * extents.z,
            rx.y * extents.x + ry.y * extents.y + rz.y * extents.z,
            rx.z * extents.x + ry.z * extents.y + rz.z * extents.z,
        );

        Self {
            min: center - world_extents,
            max: center + world_extents,
        }
    }
}

/// 3D world-space ray for object picking and physics queries.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ray {
    pub origin: Vec3,
    pub direction: Vec3,
}

impl Ray {
    pub fn new(origin: Vec3, direction: Vec3) -> Self {
        Self {
            origin,
            direction: direction.normalize_or_zero(),
        }
    }

    pub fn point_at(&self, t: f32) -> Vec3 {
        self.origin + self.direction * t
    }

    /// Slab-method Ray-AABB intersection returning the closest non-negative hit distance `t`.
    pub fn intersect_aabb(&self, aabb: &Aabb) -> Option<f32> {
        let mut t_min = 0.0_f32;
        let mut t_max = f32::INFINITY;

        for axis in 0..3 {
            let origin = self.origin[axis];
            let dir = self.direction[axis];
            let min_b = aabb.min[axis];
            let max_b = aabb.max[axis];

            if dir.abs() < 1e-7 {
                if origin < min_b || origin > max_b {
                    return None;
                }
            } else {
                let inv_d = 1.0 / dir;
                let mut t1 = (min_b - origin) * inv_d;
                let mut t2 = (max_b - origin) * inv_d;
                if t1 > t2 {
                    std::mem::swap(&mut t1, &mut t2);
                }
                t_min = t_min.max(t1);
                t_max = t_max.min(t2);
                if t_min > t_max {
                    return None;
                }
            }
        }
        Some(t_min)
    }
}

/// Six-plane view frustum extracted from a view-projection matrix (Gribb-Hartmann method).
#[derive(Debug, Clone, Copy)]
pub struct Frustum {
    /// Plane equations `ax + by + cz + d >= 0` (normalized xyz).
    planes: [Vec4; 6],
}

impl Frustum {
    pub fn from_view_projection(vp: Mat4) -> Self {
        let r0 = vp.row(0);
        let r1 = vp.row(1);
        let r2 = vp.row(2);
        let r3 = vp.row(3);

        // wgpu NDC depth is [0, 1]: near plane is r2, far plane is r3 - r2.
        let raw = [
            r3 + r0, // Left
            r3 - r0, // Right
            r3 + r1, // Bottom
            r3 - r1, // Top
            r2,      // Near (0 <= z)
            r3 - r2, // Far  (z <= w)
        ];

        let mut planes = [Vec4::ZERO; 6];
        for (dst, plane) in planes.iter_mut().zip(raw.iter()) {
            let len = plane.truncate().length();
            *dst = if len > 1e-6 { *plane / len } else { *plane };
        }
        Self { planes }
    }

    /// Returns `true` if `aabb` intersects or lies completely inside the frustum.
    pub fn intersects_aabb(&self, aabb: &Aabb) -> bool {
        let center = aabb.center();
        let extents = aabb.half_extents();

        for plane in &self.planes {
            let n = plane.truncate();
            let dist = n.dot(center) + plane.w;
            let radius = n.abs().dot(extents);
            if dist + radius < 0.0 {
                return false;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::Camera;

    #[test]
    fn frustum_accepts_visible_and_culls_behind_camera() {
        let cam = Camera::new_perspective("TestCam", 16.0 / 9.0);
        let frustum = Frustum::from_view_projection(cam.view_projection_matrix());

        let origin_box = Aabb::unit_cube();
        assert!(frustum.intersects_aabb(&origin_box));

        let behind_box = Aabb::new(Vec3::new(-1.0, -1.0, 20.0), Vec3::new(1.0, 1.0, 22.0));
        assert!(!frustum.intersects_aabb(&behind_box));
    }
}
