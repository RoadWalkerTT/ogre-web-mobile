use bytemuck::{Pod, Zeroable};
use ogre_core::{Aabb, LightType, SceneManager, Vec3};

/// Toggles for world-space visual debug overlays rendered as GPU line lists.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DebugDrawFlags {
    pub wireframe_aabb: bool,
    pub light_gizmos: bool,
}

impl DebugDrawFlags {
    pub const fn any_enabled(self) -> bool {
        self.wireframe_aabb || self.light_gizmos
    }
}

/// 24-byte colored vertex for `PrimitiveTopology::LineList`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct DebugVertex {
    pub position: [f32; 3],
    pub color: [f32; 3],
}

/// CPU staging batch for world-space debug lines (AABBs, crosshairs, gizmos).
#[derive(Debug, Default)]
pub struct DebugLineBatch {
    vertices: Vec<DebugVertex>,
}

impl DebugLineBatch {
    pub fn new() -> Self {
        Self {
            vertices: Vec::with_capacity(256),
        }
    }

    pub fn clear(&mut self) {
        self.vertices.clear();
    }

    pub fn vertices(&self) -> &[DebugVertex] {
        &self.vertices
    }

    pub fn line_count(&self) -> u32 {
        (self.vertices.len() / 2) as u32
    }

    pub fn push_line(&mut self, a: Vec3, b: Vec3, color: [f32; 3]) {
        self.vertices.push(DebugVertex {
            position: a.to_array(),
            color,
        });
        self.vertices.push(DebugVertex {
            position: b.to_array(),
            color,
        });
    }

    pub fn push_aabb(&mut self, aabb: &Aabb, color: [f32; 3]) {
        let min = aabb.min;
        let max = aabb.max;
        let c = [
            Vec3::new(min.x, min.y, min.z),
            Vec3::new(max.x, min.y, min.z),
            Vec3::new(max.x, max.y, min.z),
            Vec3::new(min.x, max.y, min.z),
            Vec3::new(min.x, min.y, max.z),
            Vec3::new(max.x, min.y, max.z),
            Vec3::new(max.x, max.y, max.z),
            Vec3::new(min.x, max.y, max.z),
        ];
        let edges = [
            (0, 1),
            (1, 2),
            (2, 3),
            (3, 0),
            (4, 5),
            (5, 6),
            (6, 7),
            (7, 4),
            (0, 4),
            (1, 5),
            (2, 6),
            (3, 7),
        ];
        for (i, j) in edges {
            self.push_line(c[i], c[j], color);
        }
    }

    pub fn push_crosshair(&mut self, center: Vec3, radius: f32, color: [f32; 3]) {
        self.push_line(center - Vec3::X * radius, center + Vec3::X * radius, color);
        self.push_line(center - Vec3::Y * radius, center + Vec3::Y * radius, color);
        self.push_line(center - Vec3::Z * radius, center + Vec3::Z * radius, color);
    }

    /// Populates debug line geometry for `scene` according to `flags`.
    pub fn build_for_scene(&mut self, scene: &SceneManager, flags: DebugDrawFlags) {
        self.clear();
        if flags.wireframe_aabb {
            for aabb in scene.visible_world_aabbs() {
                self.push_aabb(&aabb, [0.15, 0.95, 0.55]);
            }
        }
        if flags.light_gizmos {
            for light in scene.lights() {
                match light.light_type {
                    LightType::Directional => {
                        let origin = Vec3::new(0.0, 3.0, 0.0);
                        self.push_crosshair(origin, 0.35, [1.0, 0.9, 0.25]);
                        self.push_line(
                            origin,
                            origin + light.direction.normalize_or_zero() * 2.0,
                            [1.0, 0.75, 0.15],
                        );
                    }
                    LightType::Point { .. } | LightType::Spot { .. } => {
                        self.push_crosshair(light.position, 0.35, [0.35, 0.85, 1.0]);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ogre_core::{Light, MaterialId, MeshId};

    #[test]
    fn builds_aabb_and_light_debug_line_batches() {
        let mut sm = SceneManager::new("DebugTest");
        sm.create_light(Light::directional(
            "Sun",
            Vec3::new(0.0, -1.0, 0.0),
            Vec3::ONE,
            1.0,
        ));
        let root = sm.root_scene_node();
        let node = sm.create_scene_node(root, "Box").unwrap();
        let e = sm.create_entity("BoxEnt", MeshId(0), MaterialId(0));
        sm.attach_entity_to_node(e, node).unwrap();
        sm.update_scene_graph();

        let mut batch = DebugLineBatch::new();
        batch.build_for_scene(
            &sm,
            DebugDrawFlags {
                wireframe_aabb: true,
                light_gizmos: true,
            },
        );
        // 12 AABB edges + 3 crosshair lines + 1 direction ray = 16 lines (32 vertices)
        assert_eq!(batch.line_count(), 16);
        assert_eq!(batch.vertices().len(), 32);
    }
}
