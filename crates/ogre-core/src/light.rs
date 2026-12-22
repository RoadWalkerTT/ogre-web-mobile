use crate::handle::Handle;
use crate::math::Vec3;

#[derive(Debug)]
pub struct LightTag;

pub type LightHandle = Handle<LightTag>;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LightType {
    Directional,
    Point {
        range: f32,
    },
    Spot {
        range: f32,
        inner_angle_rad: f32,
        outer_angle_rad: f32,
    },
}

#[derive(Debug, Clone)]
pub struct Light {
    pub name: String,
    pub light_type: LightType,
    pub position: Vec3,
    pub direction: Vec3,
    pub color: Vec3,
    pub intensity: f32,
}

impl Light {
    pub fn directional(
        name: impl Into<String>,
        direction: Vec3,
        color: Vec3,
        intensity: f32,
    ) -> Self {
        Self {
            name: name.into(),
            light_type: LightType::Directional,
            position: Vec3::ZERO,
            direction: direction.normalize_or_zero(),
            color,
            intensity,
        }
    }
}
