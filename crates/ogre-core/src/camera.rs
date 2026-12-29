use crate::frustum::Ray;
use crate::handle::Handle;
use crate::math::{perspective_rh_wgpu, Mat4, Vec3, Vec4};

#[derive(Debug)]
pub struct CameraTag;

pub type CameraHandle = Handle<CameraTag>;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ProjectionType {
    Perspective {
        fov_y_radians: f32,
        aspect_ratio: f32,
        z_near: f32,
        z_far: f32,
    },
    /// Optical axis offset in normalized device coordinates (right and up positive).
    ShiftedPerspective {
        fov_y_radians: f32,
        aspect_ratio: f32,
        z_near: f32,
        z_far: f32,
        lens_shift: [f32; 2],
    },
    Orthographic {
        left: f32,
        right: f32,
        bottom: f32,
        top: f32,
        z_near: f32,
        z_far: f32,
    },
}

#[derive(Debug, Clone)]
pub struct Camera {
    pub name: String,
    pub position: Vec3,
    pub target: Vec3,
    pub up: Vec3,
    pub projection: ProjectionType,
}

impl Camera {
    pub fn new_perspective(name: impl Into<String>, aspect_ratio: f32) -> Self {
        Self {
            name: name.into(),
            position: Vec3::new(0.0, 2.0, 6.0),
            target: Vec3::ZERO,
            up: Vec3::Y,
            projection: ProjectionType::Perspective {
                fov_y_radians: 45.0_f32.to_radians(),
                aspect_ratio: if aspect_ratio.is_finite() {
                    aspect_ratio.max(0.001)
                } else {
                    1.0
                },
                z_near: 0.1,
                z_far: 1000.0,
            },
        }
    }

    /// Adjusts the lens without changing the viewport aspect ratio. Shifts move
    /// the optical axis in NDC, so +1 places it at the right or top edge.
    /// Invalid or singular projections leave the previous lens intact.
    pub fn set_perspective(
        &mut self,
        fov_y_radians: f32,
        z_near: f32,
        z_far: f32,
        lens_shift: [f32; 2],
    ) -> bool {
        let aspect_ratio = match self.projection {
            ProjectionType::Perspective { aspect_ratio, .. }
            | ProjectionType::ShiftedPerspective { aspect_ratio, .. } => aspect_ratio,
            ProjectionType::Orthographic { .. } => return false,
        };
        if !(0.0 < fov_y_radians
            && fov_y_radians < std::f32::consts::PI
            && 0.0 < z_near
            && z_near < z_far
            && z_far.is_finite()
            && lens_shift.iter().all(|v| v.is_finite()))
        {
            return false;
        }
        let matrix = perspective_rh_wgpu(fov_y_radians, aspect_ratio, z_near, z_far);
        if !matrix.is_finite() || !matrix.inverse().is_finite() {
            return false;
        }
        self.projection = if lens_shift == [0.0; 2] {
            ProjectionType::Perspective {
                fov_y_radians,
                aspect_ratio,
                z_near,
                z_far,
            }
        } else {
            ProjectionType::ShiftedPerspective {
                fov_y_radians,
                aspect_ratio,
                z_near,
                z_far,
                lens_shift,
            }
        };
        true
    }

    pub fn view_matrix(&self) -> Mat4 {
        let diff = self.target - self.position;
        let (target, dir) = if diff.length_squared() > 1e-8 {
            (self.target, diff.normalize())
        } else {
            (self.position + Vec3::NEG_Z, Vec3::NEG_Z)
        };
        let raw_up = self.up.normalize_or_zero();
        let up = if raw_up.length_squared() > 1e-6 && dir.dot(raw_up).abs() < 0.999 {
            raw_up
        } else if dir.y.abs() < 0.95 {
            Vec3::Y
        } else {
            Vec3::Z
        };
        Mat4::look_at_rh(self.position, target, up)
    }

    pub fn projection_matrix(&self) -> Mat4 {
        match self.projection {
            ProjectionType::Perspective {
                fov_y_radians,
                aspect_ratio,
                z_near,
                z_far,
            } => perspective_rh_wgpu(fov_y_radians, aspect_ratio, z_near, z_far),
            ProjectionType::ShiftedPerspective {
                fov_y_radians,
                aspect_ratio,
                z_near,
                z_far,
                lens_shift,
            } => {
                let mut p = perspective_rh_wgpu(fov_y_radians, aspect_ratio, z_near, z_far);
                // clip.w = -view.z, so x/y += shift * clip.w.
                p.z_axis.x = -lens_shift[0];
                p.z_axis.y = -lens_shift[1];
                p
            }
            ProjectionType::Orthographic {
                left,
                right,
                bottom,
                top,
                z_near,
                z_far,
            } => Mat4::orthographic_rh(left, right, bottom, top, z_near, z_far),
        }
    }

    pub fn view_projection_matrix(&self) -> Mat4 {
        self.projection_matrix() * self.view_matrix()
    }

    /// Casts a world-space picking [`Ray`] from normalized screen coordinates (`norm_x, norm_y in [0, 1]`,
    /// where `(0, 0)` is top-left and `(1, 1)` is bottom-right).
    pub fn screen_point_to_ray(&self, norm_x: f32, norm_y: f32) -> Ray {
        let ndc_x = norm_x * 2.0 - 1.0;
        let ndc_y = 1.0 - norm_y * 2.0;
        let inv_vp = self.view_projection_matrix().inverse();

        let near_h = inv_vp * Vec4::new(ndc_x, ndc_y, 0.0, 1.0);
        let far_h = inv_vp * Vec4::new(ndc_x, ndc_y, 1.0, 1.0);

        let near_p = near_h.truncate() / near_h.w;
        // Avoid dividing by a far-plane w that can round to zero on long lenses.
        Ray::new(near_p, far_h.truncate() - near_p * far_h.w)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn view_matrix_handles_degenerate_target_and_collinear_up() {
        let mut cam = Camera::new_perspective("Degenerate", 16.0 / 9.0);
        cam.position = Vec3::new(1.0, 2.0, 3.0);
        cam.target = cam.position;
        assert!(cam.view_matrix().is_finite());

        // Looking straight down (-Y) while up is +Y must select a safe orthogonal up vector.
        cam.position = Vec3::new(0.0, 5.0, 0.0);
        cam.target = Vec3::ZERO;
        cam.up = Vec3::Y;
        assert!(cam.view_matrix().is_finite());
        assert!(cam.view_projection_matrix().is_finite());
    }
}
