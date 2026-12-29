//! Input queries use the same visible entity handles, LODs, transforms and
//! camera as the last successful frame. No second scene traversal or GPU readback.
use super::{escape_json_str, WasmOgreEngine};
use ogre_core::{Camera, EntityHandle, Mat4, ProjectionType, RenderableInstance, Vec3, Vec4};
use std::fmt::Write;
use wasm_bindgen::prelude::*;

pub(super) struct Frame {
    view: Mat4,
    projection: Mat4,
    vp: Mat4,
    width: u32,
    height: u32,
    pub(super) rows: Vec<RenderableInstance>,
}

impl Frame {
    pub(super) fn commit_transforms(&mut self, width: u32, height: u32, changes: &[(usize, Mat4)]) {
        self.width = width;
        self.height = height;
        for &(row, world) in changes {
            self.rows[row].world_matrix = world;
        }
    }

    pub(super) fn new(
        camera: &Camera,
        width: u32,
        height: u32,
        rows: Vec<RenderableInstance>,
    ) -> Self {
        let view = camera.view_matrix();
        let projection = camera.projection_matrix();
        Self {
            view,
            projection,
            vp: projection * view,
            width,
            height,
            rows,
        }
    }
}

#[wasm_bindgen]
impl WasmOgreEngine {
    /// Vertical orthographic span in world units. Resizing preserves this span.
    pub fn set_camera_orthographic(&mut self, height: f32, near: f32, far: f32) -> bool {
        let Some(camera) = self.scene.active_camera_mut() else {
            return false;
        };
        let top = height * 0.5;
        let right = top * (self.width as f32 / self.height as f32);
        if !(top > 0.0
            && top.is_finite()
            && right > 0.0
            && right.is_finite()
            && near >= 0.0
            && far > near
            && far.is_finite())
        {
            return false;
        }
        let matrix = Mat4::orthographic_rh(-right, right, -top, top, near, far);
        if !matrix.is_finite() || !matrix.inverse().is_finite() {
            return false;
        }
        camera.projection = ProjectionType::Orthographic {
            left: -right,
            right,
            bottom: -top,
            top,
            z_near: near,
            z_far: far,
        };
        true
    }

    /// Column-major view, projection, view-projection and backing size.
    pub fn frame_projection(&self) -> Vec<f32> {
        let Some(frame) = &self.pick_frame else {
            return vec![];
        };
        let mut values = Vec::with_capacity(50);
        for matrix in [frame.view, frame.projection, frame.vp] {
            values.extend_from_slice(&matrix.to_cols_array());
        }
        values.extend([frame.width as f32, frame.height as f32]);
        values
    }

    pub fn set_entity_query(&mut self, handle: u64, mask: u32, id: String) -> bool {
        self.scene
            .set_entity_query(EntityHandle::from_u64(handle), mask, id)
    }

    /// Returns one triangle contact per entity, ordered by camera depth.
    /// Coordinates, viewport dimensions and radius use the same screen units.
    #[allow(clippy::too_many_arguments)]
    pub fn pick_entities_at_screen(
        &self,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        radius: f32,
        mask: u32,
        limit: u32,
    ) -> String {
        let Some(frame) = self.pick_frame.as_ref() else {
            return "[]".into();
        };
        if !(x >= 0.0
            && x <= width
            && width > 0.0
            && width.is_finite()
            && y >= 0.0
            && y <= height
            && height > 0.0
            && height.is_finite()
            && radius >= 0.0
            && radius.is_finite()
            && mask != 0
            && limit != 0)
        {
            return "[]".into();
        }
        let query = Query::new(frame, x, y, width, height, radius);
        let mut hits = Vec::new();
        for item in &frame.rows {
            let Some((name, layers, id)) = self.scene.entity_query(item.entity) else {
                continue;
            };
            if mask & layers == 0 {
                continue;
            }
            let Some(mesh) = self.meshes.get(item.mesh_id.0 as usize) else {
                continue;
            };
            // For the built-in box reject in local space against a narrow
            // pointer frustum before testing triangles. Imported mesh bounds
            // can be conservative proxies, so never assume they are unit boxes.
            if item.mesh_id.0 == 0 && !query.overlaps_box(frame.vp * item.world_matrix) {
                continue;
            }
            let mut best = None;
            for (triangle, indices) in mesh.indices.chunks_exact(3).enumerate() {
                let vertex = |i: u32| {
                    mesh.vertices.get(i as usize).map(|v| {
                        item.world_matrix
                            .transform_point3(Vec3::from_array(v.position))
                    })
                };
                let (Some(a), Some(b), Some(c)) =
                    (vertex(indices[0]), vertex(indices[1]), vertex(indices[2]))
                else {
                    continue;
                };
                let normal = (b - a).cross(c - a).normalize_or_zero();
                if normal == Vec3::ZERO {
                    continue;
                }
                query.test([a, b, c], triangle, normal, &mut best);
            }
            if let Some(hit) = best {
                hits.push((item.entity.to_u64(), name, id, hit));
            }
        }
        // With a finite result budget, retain direct intersections ahead of
        // near misses. The selected subset is always returned in depth order.
        if radius > 0.0 && hits.len() > limit as usize {
            hits.select_nth_unstable_by(limit as usize, |a, b| {
                a.3.offset
                    .total_cmp(&b.3.offset)
                    .then_with(|| a.3.depth.total_cmp(&b.3.depth))
                    .then_with(|| a.0.cmp(&b.0))
            });
            hits.truncate(limit as usize);
        }
        hits.sort_unstable_by(|a, b| {
            a.3.depth
                .total_cmp(&b.3.depth)
                .then_with(|| a.3.offset.total_cmp(&b.3.offset))
                .then_with(|| a.0.cmp(&b.0))
        });
        let mut out = String::from("[");
        for (entity, name, id, hit) in hits.into_iter().take(limit as usize) {
            if out.len() > 1 {
                out.push(',');
            }
            let [x, y, z] = hit.point.to_array();
            let [nx, ny, nz] = hit.normal.to_array();
            let distance = hit.point.distance(query.origin);
            let _ = write!(
                out,
                concat!(
                    r#"{{"entity":"{}","name":"{}","id":"{}","triangle":{},"depth":{},"distance":{},"#,
                    r#""point":{{"x":{},"y":{},"z":{}}},"normal":{{"x":{},"y":{},"z":{}}},"#,
                    r#""pointerDistance":{},"direct":{}}}"#
                ),
                entity,
                escape_json_str(name),
                escape_json_str(id),
                hit.triangle,
                hit.depth,
                distance,
                x,
                y,
                z,
                nx,
                ny,
                nz,
                hit.offset,
                hit.offset == 0.0
            );
        }
        out.push(']');
        out
    }
}

struct Contact {
    point: Vec3,
    normal: Vec3,
    triangle: usize,
    offset: f32,
    depth: f32,
}

#[derive(Clone, Copy)]
struct Vertex {
    world: Vec3,
    clip: Vec4,
}

struct Query<'a> {
    frame: &'a Frame,
    origin: Vec3,
    pointer: Vec3,
    scale: Vec3,
    radius: f32,
}

impl<'a> Query<'a> {
    fn new(frame: &'a Frame, x: f32, y: f32, width: f32, height: f32, radius: f32) -> Self {
        let pointer = Vec3::new(2.0 * x / width - 1.0, 1.0 - 2.0 * y / height, 0.0);
        let origin = frame.vp.inverse().project_point3(pointer);
        Self {
            frame,
            origin,
            pointer,
            scale: Vec3::new(width * 0.5, -height * 0.5, 0.0),
            radius,
        }
    }

    fn overlaps_box(&self, m: Mat4) -> bool {
        let w = m.row(3);
        let x = (m.row(0) - w * self.pointer.x) * self.scale.x;
        let y = (m.row(1) - w * self.pointer.y) * self.scale.y;
        [x, -x, y, -y].iter().all(|p| {
            let plane = *p + (self.radius + 0.001) * w;
            plane.w + plane.truncate().abs().element_sum() * 0.5 >= 0.0
        })
    }

    fn test(&self, points: [Vec3; 3], triangle: usize, normal: Vec3, best: &mut Option<Contact>) {
        let vertices = points.map(|world| Vertex {
            world,
            clip: self.frame.vp * world.extend(1.0),
        });
        let accept = |v: &Vertex| {
            v.clip.z >= 0.0
                && v.clip.z <= v.clip.w
                && (self.radius == 0.0 || v.clip.x.abs().max(v.clip.y.abs()) <= v.clip.w)
        };
        if vertices.iter().all(accept) {
            self.contact(vertices, triangle, normal, best);
            return;
        }
        // Clip near/far crossings before division. Radius queries also clip
        // the edges, so off-screen fragments cannot become near misses.
        let mut poly = vertices.to_vec();
        for plane in [
            Vec4::Z,
            Vec4::W - Vec4::Z,
            Vec4::W + Vec4::X,
            Vec4::W - Vec4::X,
            Vec4::W + Vec4::Y,
            Vec4::W - Vec4::Y,
        ] {
            let Some(mut prev) = poly.last().copied() else {
                return;
            };
            let mut a = plane.dot(prev.clip);
            let mut next = Vec::with_capacity(poly.len() + 1);
            for cur in poly {
                let b = plane.dot(cur.clip);
                if (a >= 0.0) != (b >= 0.0) {
                    let t = a / (a - b);
                    next.push(Vertex {
                        world: prev.world.lerp(cur.world, t),
                        clip: prev.clip.lerp(cur.clip, t),
                    });
                }
                if b >= 0.0 {
                    next.push(cur);
                }
                prev = cur;
                a = b;
            }
            poly = next;
        }
        for i in 2..poly.len() {
            self.contact([poly[0], poly[i - 1], poly[i]], triangle, normal, best);
        }
    }

    fn contact(&self, tri: [Vertex; 3], triangle: usize, normal: Vec3, best: &mut Option<Contact>) {
        let p = tri.map(|v| (v.clip.truncate() / v.clip.w - self.pointer) * self.scale);
        let edge = |a: Vec3, b: Vec3| a.x * b.y - a.y * b.x;
        let area = Vec3::new(edge(p[1], p[2]), edge(p[2], p[0]), edge(p[0], p[1]));
        let total = area.element_sum();
        if total == 0.0 || !total.is_finite() {
            return;
        }
        let mut weights = area / total;
        let mut offset = 0.0;
        if weights.min_element() < 0.0 {
            if self.radius == 0.0 {
                return;
            }
            let mut nearest = f32::INFINITY;
            for i in 0..3 {
                let j = (i + 1) % 3;
                let line = p[j] - p[i];
                let t = (-line.dot(p[i]) / line.length_squared()).clamp(0.0, 1.0);
                let sq = (p[i] + t * line).length_squared();
                if sq < nearest {
                    nearest = sq;
                    weights = Vec3::ZERO;
                    weights[i] = 1.0 - t;
                    weights[j] = t;
                }
            }
            offset = nearest.sqrt();
            if offset > self.radius {
                return;
            }
        }
        // Screen barycentrics become world barycentrics only after division
        // by homogeneous w. This matters on ramps and tilted track segments.
        weights /= Vec3::new(tri[0].clip.w, tri[1].clip.w, tri[2].clip.w);
        weights /= weights.element_sum();
        let point = tri[0].world * weights.x + tri[1].world * weights.y + tri[2].world * weights.z;
        let depth = -self.frame.view.transform_point3(point).z;
        if !point.is_finite() || !depth.is_finite() || !point.distance(self.origin).is_finite() {
            return;
        }
        if best
            .as_ref()
            .is_none_or(|old| offset < old.offset || (offset == old.offset && depth < old.depth))
        {
            *best = Some(Contact {
                point,
                normal,
                triangle,
                offset,
                depth,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span_scene() -> WasmOgreEngine {
        let mut engine = WasmOgreEngine::new("camera".into(), 1600, 1200);
        engine.set_camera_position(0.0, 0.0, 10.0);
        engine.set_camera_target(0.0, 0.0, 0.0);
        assert!(engine.set_camera_orthographic(6.0, 0.1, 20.0));
        engine
    }

    fn attach(engine: &mut WasmOgreEngine, name: &str, x: f32, z: f32, mask: u32) -> (u64, u64) {
        let n = engine
            .create_child_scene_node(engine.root_scene_node(), name.into())
            .unwrap();
        engine.set_node_position(n, x, 0.0, z).unwrap();
        let e = engine
            .create_entity_and_attach(name.into(), 0, 0, n)
            .unwrap();
        assert!(engine.set_entity_query(e, mask, format!("part-{name}")));
        (n, e)
    }

    #[test]
    fn hits_use_drawn_transforms_and_live_handles() {
        let mut engine = span_scene();
        let (_, low) = attach(&mut engine, "low", 0.0, 0.0, 1);
        let (node, high) = attach(&mut engine, "high", 0.0, 2.0, 1);
        attach(&mut engine, "train", 0.0, 4.0, 2);
        let pick = |engine: &WasmOgreEngine, limit| {
            engine.pick_entities_at_screen(400.0, 300.0, 800.0, 600.0, 0.0, 1, limit)
        };
        assert!(engine.frame_projection().is_empty());
        assert_eq!(pick(&engine, 10), "[]");
        engine.step_frame().unwrap();
        let both = pick(&engine, 10);
        assert!(!both.contains("train"));
        assert!(both.find("part-high").unwrap() < both.find("part-low").unwrap());
        assert!(both.contains(r#""point":{"x":0,"y":0,"z":2.5}"#));
        assert!(both.contains(r#""normal":{"x":0,"y":0,"z":1}"#));
        assert!(!pick(&engine, 1).contains("part-low"));
        engine.set_node_position(node, 8.0, 0.0, 0.0).unwrap();
        assert_eq!(both, pick(&engine, 10));
        engine.step_frame().unwrap();
        assert!(!pick(&engine, 10).contains("part-high"));
        assert!(engine.set_entity_query(low, 0, String::new()));
        assert_eq!(pick(&engine, 10), "[]");
        assert_eq!(engine.destroy_node_subtree(node), 1);
        attach(&mut engine, "replacement", 0.0, 0.0, 4);
        assert!(!engine.set_entity_query(high, 1, "invalid".into()));
    }

    #[test]
    fn clipped_radius_and_direct_priority_are_in_css_pixels() {
        let mut engine = span_scene();
        attach(&mut engine, "edge", 0.55, 4.0, 1);
        attach(&mut engine, "middle", 0.0, 0.0, 2);
        engine.step_frame().unwrap();
        let pick = |r, mask, limit| {
            engine.pick_entities_at_screen(400.0, 300.0, 800.0, 600.0, r, mask, limit)
        };
        assert_eq!(pick(4.0, 1, 1), "[]");
        assert!(pick(6.0, 1, 1).contains(r#""direct":false"#));
        assert!(pick(6.0, 3, 1).contains("part-middle"));
        assert!(pick(6.0, 3, 2).contains("part-edge"));
        assert_eq!(pick(6.0, 3, 0), "[]");
        assert_eq!(pick(6.0, 0, 2), "[]");
    }

    #[test]
    fn lens_switch_and_resize_affect_the_next_frame_only() {
        let mut engine = span_scene();
        engine.step_frame().unwrap();
        let first = engine.frame_projection();
        assert_eq!(&first[48..], &[1600.0, 1200.0]);
        engine.resize(3200, 1200);
        assert_eq!(first, engine.frame_projection());
        engine.step_frame().unwrap();
        let wide = engine.frame_projection();
        assert_eq!(first[16], wide[16] * 2.0);
        assert_eq!(first[21], wide[21]);
        assert!(!engine.set_camera_orthographic(0.0, 0.1, 100.0));
        assert!(engine.set_camera_perspective(0.8, 0.1, 100.0, 0.2, -0.1));
        engine.step_frame().unwrap();
        let shifted = engine.frame_projection();
        assert_eq!(&shifted[24..26], &[-0.2, 0.1]);
    }
}
