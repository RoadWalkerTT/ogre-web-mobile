mod instances;
mod visibility;

use crate::camera::{Camera, CameraHandle, ProjectionType};
use crate::entity::{Entity, EntityHandle, LodLevel, MaterialId, MeshId};
use crate::error::CoreError;
use crate::frustum::{Aabb, Frustum, Ray};
use crate::light::{Light, LightHandle, LightType};
use crate::math::{Mat4, Vec3};
use crate::scene_node::{NodeHandle, TransformStorage};

/// Result of a world-space or screen-space raycast picking query.
#[derive(Debug, Clone)]
pub struct RayHit {
    pub entity: EntityHandle,
    pub node: NodeHandle,
    pub name: String,
    pub distance: f32,
    pub point: Vec3,
}

/// Extracted DOD draw payload submitted to `ogre-render` each frame.
#[derive(Debug, Clone, Copy)]
pub struct RenderableInstance {
    pub entity: EntityHandle,
    pub mesh_id: MeshId,
    pub material_id: MaterialId,
    pub world_matrix: Mat4,
    /// `0` = identity (unskinned); `1..N` = per-skeleton dynamic skinning palette slot.
    pub skin_index: u32,
    pub cast_shadows: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CullingStats {
    pub total_entities: usize,
    pub visible_entities: usize,
    pub culled_entities: usize,
}

/// Classic OGRE SceneManager facade backed by DOD SoA transform storage.
#[derive(Debug)]
pub struct SceneManager {
    name: String,
    nodes: TransformStorage,
    entities: Vec<Option<Entity>>,
    entity_generations: Vec<u32>,
    // Keep optional query metadata outside the hot renderable extraction path.
    queries: std::collections::HashMap<EntityHandle, (u32, String)>,
    cameras: Vec<Option<Camera>>,
    camera_generations: Vec<u32>,
    // None retains the initial fallback. Some(empty) explicitly disables direct light.
    lights: Option<Vec<Light>>,
    ambient_light: Vec3,
    active_camera: Option<CameraHandle>,
    frustum_culling_enabled: bool,
    last_culling_stats: CullingStats,
    visibility_index: visibility::VisibilityIndex,
}

impl SceneManager {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            nodes: TransformStorage::new(),
            entities: Vec::new(),
            entity_generations: Vec::new(),
            queries: std::collections::HashMap::new(),
            cameras: Vec::new(),
            camera_generations: Vec::new(),
            lights: None,
            ambient_light: Vec3::splat(0.15),
            active_camera: None,
            frustum_culling_enabled: true,
            last_culling_stats: CullingStats::default(),
            visibility_index: visibility::VisibilityIndex::default(),
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub const fn root_scene_node(&self) -> NodeHandle {
        self.nodes.root_handle()
    }

    pub fn nodes(&self) -> &TransformStorage {
        &self.nodes
    }

    pub fn nodes_mut(&mut self) -> &mut TransformStorage {
        &mut self.nodes
    }

    pub fn set_frustum_culling_enabled(&mut self, enabled: bool) {
        self.frustum_culling_enabled = enabled;
    }

    pub const fn frustum_culling_enabled(&self) -> bool {
        self.frustum_culling_enabled
    }

    pub const fn last_culling_stats(&self) -> CullingStats {
        self.last_culling_stats
    }

    pub fn create_scene_node(
        &mut self,
        parent: NodeHandle,
        name: impl Into<String>,
    ) -> Result<NodeHandle, CoreError> {
        self.nodes.create_child(parent, name)
    }

    /// Destroys `root` and all descendant nodes iteratively, removing every entity attached to
    /// those nodes while leaving sibling subtrees intact.
    pub fn destroy_node_subtree(&mut self, root: NodeHandle) -> Result<usize, CoreError> {
        let destroyed = self.nodes.destroy_subtree(root)?;
        self.visibility_index.invalidate();
        let destroyed_set: std::collections::HashSet<NodeHandle> =
            destroyed.iter().copied().collect();
        for (idx, slot) in self.entities.iter_mut().enumerate() {
            let should_remove = slot
                .as_ref()
                .and_then(|e| e.attached_node)
                .is_some_and(|n| destroyed_set.contains(&n));
            if should_remove {
                self.queries
                    .remove(&EntityHandle::new(idx as u32, self.entity_generations[idx]));
                *slot = None;
                self.entity_generations[idx] = self.entity_generations[idx].wrapping_add(1);
            }
        }
        Ok(destroyed.len())
    }

    pub fn create_entity(
        &mut self,
        name: impl Into<String>,
        mesh_id: MeshId,
        material_id: MaterialId,
    ) -> EntityHandle {
        self.create_entity_with_bounds(name, mesh_id, material_id, Aabb::unit_cube())
    }

    pub fn create_entity_with_bounds(
        &mut self,
        name: impl Into<String>,
        mesh_id: MeshId,
        material_id: MaterialId,
        local_bounds: Aabb,
    ) -> EntityHandle {
        let index = self.entities.len() as u32;
        self.entities.push(Some(Entity {
            name: name.into(),
            mesh_id,
            material_id,
            local_bounds,
            lod_levels: Vec::new(),
            attached_node: None,
            skin_index: None,
            visible: true,
            cast_shadows: true,
        }));
        self.entity_generations.push(0);
        self.visibility_index.invalidate();
        EntityHandle::new(index, 0)
    }

    /// Assign a query layer mask and optional caller ID. A zero mask excludes
    /// the object from picking without changing visibility or shadows.
    pub fn set_entity_query(&mut self, handle: EntityHandle, mask: u32, id: String) -> bool {
        if self.entity_query(handle).is_none() {
            return false;
        }
        if mask == 1 && id.is_empty() {
            self.queries.remove(&handle);
        } else {
            self.queries.insert(handle, (mask, id));
        }
        true
    }

    /// Returns (name, query mask, application ID) for a live entity.
    pub fn entity_query(&self, handle: EntityHandle) -> Option<(&str, u32, &str)> {
        let i = handle.index() as usize;
        if self.entity_generations.get(i) != Some(&handle.generation()) {
            return None;
        }
        let e = self.entities.get(i)?.as_ref()?;
        let (mask, id) = self
            .queries
            .get(&handle)
            .map_or((1, ""), |(mask, id)| (*mask, id.as_str()));
        Some((&e.name, mask, id))
    }

    pub fn set_entity_material(
        &mut self,
        entity: EntityHandle,
        material_id: MaterialId,
    ) -> Result<(), CoreError> {
        let idx = entity.index() as usize;
        if idx < self.entities.len() && self.entity_generations[idx] == entity.generation() {
            if let Some(ent) = &mut self.entities[idx] {
                ent.material_id = material_id;
                self.visibility_index.invalidate();
                return Ok(());
            }
        }
        Err(CoreError::InvalidEntityHandle {
            index: entity.index(),
            generation: entity.generation(),
        })
    }

    /// Assigns an independent 1-based skeleton skin palette slot (`None` resets to unskinned slot `0`).
    pub fn set_entity_skin(
        &mut self,
        entity: EntityHandle,
        skin_index: Option<u32>,
    ) -> Result<(), CoreError> {
        let idx = entity.index() as usize;
        if idx < self.entities.len() && self.entity_generations[idx] == entity.generation() {
            if let Some(ent) = &mut self.entities[idx] {
                ent.skin_index = skin_index;
                self.visibility_index.invalidate();
                return Ok(());
            }
        }
        Err(CoreError::InvalidEntityHandle {
            index: entity.index(),
            generation: entity.generation(),
        })
    }

    /// Controls whether an entity writes depth into the Cascaded Shadow Map pass.
    pub fn set_entity_cast_shadows(
        &mut self,
        entity: EntityHandle,
        cast_shadows: bool,
    ) -> Result<(), CoreError> {
        let idx = entity.index() as usize;
        if idx < self.entities.len() && self.entity_generations[idx] == entity.generation() {
            if let Some(ent) = &mut self.entities[idx] {
                ent.cast_shadows = cast_shadows;
                self.visibility_index.invalidate();
                return Ok(());
            }
        }
        Err(CoreError::InvalidEntityHandle {
            index: entity.index(),
            generation: entity.generation(),
        })
    }

    /// Configures automatic distance-based LOD mesh levels (sorted ascending by `max_distance`).
    pub fn set_entity_lods(
        &mut self,
        entity: EntityHandle,
        mut levels: Vec<LodLevel>,
    ) -> Result<(), CoreError> {
        levels.sort_by(|a, b| a.max_distance.total_cmp(&b.max_distance));
        let idx = entity.index() as usize;
        if idx < self.entities.len() && self.entity_generations[idx] == entity.generation() {
            if let Some(ent) = &mut self.entities[idx] {
                ent.lod_levels = levels;
                self.visibility_index.invalidate();
                return Ok(());
            }
        }
        Err(CoreError::InvalidEntityHandle {
            index: entity.index(),
            generation: entity.generation(),
        })
    }

    pub fn attach_entity_to_node(
        &mut self,
        entity: EntityHandle,
        node: NodeHandle,
    ) -> Result<(), CoreError> {
        if !self.nodes.is_valid(node) {
            return Err(CoreError::InvalidNodeHandle {
                index: node.index(),
                generation: node.generation(),
            });
        }
        let idx = entity.index() as usize;
        let valid = idx < self.entities.len()
            && self.entity_generations[idx] == entity.generation()
            && self.entities[idx].is_some();
        if !valid {
            return Err(CoreError::InvalidEntityHandle {
                index: entity.index(),
                generation: entity.generation(),
            });
        }
        if let Some(ent) = &mut self.entities[idx] {
            ent.attached_node = Some(node);
            self.visibility_index.invalidate();
        }
        Ok(())
    }

    pub fn create_camera(&mut self, name: impl Into<String>, aspect_ratio: f32) -> CameraHandle {
        let index = self.cameras.len() as u32;
        self.cameras
            .push(Some(Camera::new_perspective(name, aspect_ratio)));
        self.camera_generations.push(0);
        let handle = CameraHandle::new(index, 0);
        if self.active_camera.is_none() {
            self.active_camera = Some(handle);
        }
        handle
    }

    pub fn set_active_camera(&mut self, handle: CameraHandle) -> Result<(), CoreError> {
        self.camera(handle)?;
        self.active_camera = Some(handle);
        Ok(())
    }

    pub fn active_camera(&self) -> Option<&Camera> {
        let handle = self.active_camera?;
        self.camera(handle).ok()
    }

    pub fn active_camera_mut(&mut self) -> Option<&mut Camera> {
        let handle = self.active_camera?;
        self.camera_mut(handle).ok()
    }

    pub fn camera(&self, handle: CameraHandle) -> Result<&Camera, CoreError> {
        let idx = handle.index() as usize;
        if idx < self.cameras.len() && self.camera_generations[idx] == handle.generation() {
            if let Some(cam) = &self.cameras[idx] {
                return Ok(cam);
            }
        }
        Err(CoreError::InvalidCameraHandle {
            index: handle.index(),
            generation: handle.generation(),
        })
    }

    pub fn camera_mut(&mut self, handle: CameraHandle) -> Result<&mut Camera, CoreError> {
        let idx = handle.index() as usize;
        if idx < self.cameras.len() && self.camera_generations[idx] == handle.generation() {
            if let Some(cam) = &mut self.cameras[idx] {
                return Ok(cam);
            }
        }
        Err(CoreError::InvalidCameraHandle {
            index: handle.index(),
            generation: handle.generation(),
        })
    }

    pub fn update_active_camera_aspect(&mut self, aspect_ratio: f32) {
        if !aspect_ratio.is_finite() {
            return;
        }
        if let Some(handle) = self.active_camera {
            if let Ok(cam) = self.camera_mut(handle) {
                match &mut cam.projection {
                    ProjectionType::Perspective {
                        aspect_ratio: ratio,
                        ..
                    }
                    | ProjectionType::ShiftedPerspective {
                        aspect_ratio: ratio,
                        ..
                    } => {
                        *ratio = aspect_ratio.clamp(0.001, 100.0);
                    }
                    ProjectionType::Orthographic { .. } => {}
                }
            }
        }
    }

    pub fn create_light(&mut self, light: Light) -> LightHandle {
        let lights = self.lights.get_or_insert_with(Vec::new);
        let index = lights.len() as u32;
        lights.push(light);
        LightHandle::new(index, 0)
    }

    pub fn lights(&self) -> &[Light] {
        self.lights.as_deref().unwrap_or_default()
    }

    /// Only an untouched scene receives the renderer's default directional light.
    pub fn uses_default_light(&self) -> bool {
        self.lights.is_none()
    }

    /// Replace the directional/point lights from packed `[xyz, rgb, intensity, range]` rows.
    /// Zero range denotes a direction and positive range denotes a position.
    /// Validate the entire batch first, then reuse existing slots and names.
    pub fn set_lights_packed(&mut self, data: &[f32]) -> bool {
        let rows = data.chunks_exact(8);
        if !rows.remainder().is_empty()
            || rows.clone().any(|d| {
                !d.iter().all(|v| v.is_finite())
                    || d[3..].iter().any(|&v| v < 0.0)
                    || (d[7] == 0.0 && d[6] > 0.0 && Vec3::from_slice(d).try_normalize().is_none())
            })
        {
            return false;
        }
        let lights = self.lights.get_or_insert_with(Vec::new);
        lights.resize_with(rows.len(), || {
            Light::directional("", Vec3::NEG_Y, Vec3::ZERO, 0.0)
        });
        for (light, d) in lights.iter_mut().zip(rows) {
            light.color = Vec3::from_slice(&d[3..]);
            light.intensity = d[6];
            if d[7] == 0.0 {
                light.light_type = LightType::Directional;
                light.position = Vec3::ZERO;
                light.direction = Vec3::from_slice(d).try_normalize().unwrap_or(Vec3::NEG_Y);
            } else {
                light.light_type = LightType::Point { range: d[7] };
                light.position = Vec3::from_slice(d);
                light.direction = Vec3::ZERO;
            }
        }
        true
    }

    pub fn set_ambient_light(&mut self, color: Vec3) {
        self.ambient_light = color;
    }

    pub fn ambient_light(&self) -> Vec3 {
        self.ambient_light
    }

    /// Updates all dirty scene nodes in DOD batches and returns count of recalculated nodes.
    pub fn update_scene_graph(&mut self) -> usize {
        self.nodes.update_world_transforms()
    }

    /// Returns `(mesh_ids, material_ids, skin_slots)` currently referenced by any live entity in
    /// the scene (including invisible entities, detached entities, and LOD mesh references).
    pub fn live_resource_references(
        &self,
    ) -> (
        std::collections::HashSet<u32>,
        std::collections::HashSet<u32>,
        std::collections::HashSet<u32>,
    ) {
        let mut meshes = std::collections::HashSet::new();
        let mut materials = std::collections::HashSet::new();
        let mut skins = std::collections::HashSet::new();
        for entity in self.entities.iter().flatten() {
            meshes.insert(entity.mesh_id.0);
            for lod in &entity.lod_levels {
                meshes.insert(lod.mesh_id.0);
            }
            materials.insert(entity.material_id.0);
            if let Some(skin_slot) = entity.skin_index {
                skins.insert(skin_slot);
            }
        }
        (meshes, materials, skins)
    }

    /// Extracts flat draw payloads for all visible attached entities (without frustum culling).
    pub fn collect_renderables(&self) -> Vec<RenderableInstance> {
        let mut out = Vec::with_capacity(self.entities.len());
        for (idx, maybe_entity) in self.entities.iter().enumerate() {
            let Some(entity) = maybe_entity else {
                continue;
            };
            if !entity.visible {
                continue;
            }
            let Some(node) = entity.attached_node else {
                continue;
            };
            if let Ok(world_matrix) = self.nodes.world_matrix(node) {
                out.push(RenderableInstance {
                    entity: EntityHandle::new(idx as u32, self.entity_generations[idx]),
                    mesh_id: entity.mesh_id,
                    material_id: entity.material_id,
                    world_matrix,
                    skin_index: entity.skin_index.unwrap_or(0),
                    cast_shadows: entity.cast_shadows,
                });
            }
        }
        out
    }

    /// Returns world-space AABBs for all visible attached entities (used by debug wireframe overlays).
    pub fn visible_world_aabbs(&self) -> Vec<Aabb> {
        let mut out = Vec::with_capacity(self.entities.len());
        for entity in self.entities.iter().flatten() {
            if !entity.visible {
                continue;
            }
            if let Some(node) = entity.attached_node {
                if let Ok(world_matrix) = self.nodes.world_matrix(node) {
                    out.push(entity.local_bounds.transform(world_matrix));
                }
            }
        }
        out
    }

    /// Extracts frustum-culled draw payloads against the active camera, resolves automatic LODs,
    /// and records culling stats.
    pub fn collect_visible_renderables(&mut self) -> Vec<RenderableInstance> {
        let active_cam = self.active_camera();
        let cam_pos = active_cam.map(|c| c.position);
        let frustum = if self.frustum_culling_enabled {
            active_cam.map(|cam| Frustum::from_view_projection(cam.view_projection_matrix()))
        } else {
            None
        };

        let mut total = 0usize;
        let mut culled = 0usize;
        let mut out = Vec::with_capacity(self.entities.len());

        for (idx, maybe_entity) in self.entities.iter().enumerate() {
            let Some(entity) = maybe_entity else {
                continue;
            };
            if !entity.visible {
                continue;
            }
            let Some(node) = entity.attached_node else {
                continue;
            };
            let Ok(world_matrix) = self.nodes.world_matrix(node) else {
                continue;
            };
            total += 1;

            let Some(resolved_mesh) =
                visibility::visible_mesh(entity, world_matrix, frustum.as_ref(), cam_pos)
            else {
                culled += 1;
                continue;
            };

            out.push(RenderableInstance {
                entity: EntityHandle::new(idx as u32, self.entity_generations[idx]),
                mesh_id: resolved_mesh,
                material_id: entity.material_id,
                world_matrix,
                skin_index: entity.skin_index.unwrap_or(0),
                cast_shadows: entity.cast_shadows,
            });
        }

        self.last_culling_stats = CullingStats {
            total_entities: total,
            visible_entities: out.len(),
            culled_entities: culled,
        };
        out
    }

    /// Finds the closest visible entity intersecting `ray` in world space.
    pub fn pick_entity_by_ray(&mut self, ray: Ray) -> Option<RayHit> {
        self.update_scene_graph();
        let mut best: Option<RayHit> = None;

        for (idx, maybe_entity) in self.entities.iter().enumerate() {
            let Some(entity) = maybe_entity else {
                continue;
            };
            if !entity.visible {
                continue;
            }
            let Some(node) = entity.attached_node else {
                continue;
            };
            let Ok(world_matrix) = self.nodes.world_matrix(node) else {
                continue;
            };
            let handle = EntityHandle::new(idx as u32, self.entity_generations[idx]);
            if self
                .queries
                .get(&handle)
                .is_some_and(|(mask, _)| *mask == 0)
            {
                continue;
            }
            let world_aabb = entity.local_bounds.transform(world_matrix);
            if let Some(dist) = ray.intersect_aabb(&world_aabb) {
                let closer = best.as_ref().is_none_or(|b| dist < b.distance);
                if closer {
                    best = Some(RayHit {
                        entity: EntityHandle::new(idx as u32, self.entity_generations[idx]),
                        node,
                        name: entity.name.clone(),
                        distance: dist,
                        point: ray.point_at(dist),
                    });
                }
            }
        }

        best
    }

    /// Casts a ray through normalized screen coordinates (`norm_x, norm_y in [0, 1]`)
    /// from the active camera and returns the closest hit entity.
    pub fn pick_entity_at_screen(&mut self, norm_x: f32, norm_y: f32) -> Option<RayHit> {
        if !(0.0..=1.0).contains(&norm_x) || !(0.0..=1.0).contains(&norm_y) {
            return None;
        }
        let camera = self.active_camera()?;
        let ray = camera.screen_point_to_ray(norm_x, norm_y);
        let z_far = match camera.projection {
            ProjectionType::Perspective { z_far, .. }
            | ProjectionType::ShiftedPerspective { z_far, .. }
            | ProjectionType::Orthographic { z_far, .. } => z_far,
        };
        // The ray begins on the near plane. Limit its length by camera depth,
        // not world distance along an oblique ray at the edge of the screen.
        let view = camera.view_matrix();
        let hit = self.pick_entity_by_ray(ray)?;
        (-view.transform_point3(hit.point).z <= z_far).then_some(hit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collects_attached_visible_entities() {
        let mut sm = SceneManager::new("MainScene");
        let root = sm.root_scene_node();
        let node = sm.create_scene_node(root, "CubeNode").unwrap();
        sm.nodes_mut()
            .set_position(node, Vec3::new(1.0, 2.0, 3.0))
            .unwrap();

        let entity = sm.create_entity("Cube", MeshId(0), MaterialId(0));
        sm.attach_entity_to_node(entity, node).unwrap();
        sm.update_scene_graph();

        let items = sm.collect_renderables();
        assert_eq!(items.len(), 1);
        let pos = items[0].world_matrix.transform_point3(Vec3::ZERO);
        assert!((pos - Vec3::new(1.0, 2.0, 3.0)).length() < 1e-5);
    }

    #[test]
    fn frustum_culling_filters_offscreen_entities() {
        let mut sm = SceneManager::new("CullTest");
        sm.create_camera("Main", 16.0 / 9.0);
        let root = sm.root_scene_node();

        let visible_node = sm.create_scene_node(root, "Visible").unwrap();
        sm.nodes_mut()
            .set_position(visible_node, Vec3::ZERO)
            .unwrap();
        let e1 = sm.create_entity("E1", MeshId(0), MaterialId(0));
        sm.attach_entity_to_node(e1, visible_node).unwrap();

        let hidden_node = sm.create_scene_node(root, "BehindCamera").unwrap();
        sm.nodes_mut()
            .set_position(hidden_node, Vec3::new(0.0, 0.0, 50.0))
            .unwrap();
        let e2 = sm.create_entity("E2", MeshId(0), MaterialId(0));
        sm.attach_entity_to_node(e2, hidden_node).unwrap();

        sm.update_scene_graph();
        let visible = sm.collect_visible_renderables();
        assert_eq!(visible.len(), 1);
        assert_eq!(sm.last_culling_stats().total_entities, 2);
        assert_eq!(sm.last_culling_stats().culled_entities, 1);
    }

    #[test]
    fn lens_shift_and_clipping_match_rendering_culling_and_edge_picks() {
        let mut sm = SceneManager::new("Edge");
        sm.create_camera("Camera", 1.0);
        let node = sm
            .create_scene_node(sm.root_scene_node(), "Target")
            .unwrap();
        let entity = sm.create_entity("Cube", MeshId(0), MaterialId(0));
        sm.attach_entity_to_node(entity, node).unwrap();
        let cam = sm.active_camera_mut().unwrap();
        cam.position = Vec3::ZERO;
        cam.target = Vec3::NEG_Z;
        for (aspect, depth, fov) in [
            (16. / 9., 5., 1.1_f32),
            (9. / 16., 5., 1.1),
            (2., 0.13, 0.42),
        ] {
            // Without the horizontal shift this target would lie beyond the right edge.
            let half_height = depth * (0.5 * fov).tan();
            let position = Vec3::new(1.26 * aspect * half_height, 0.66 * half_height, -depth);
            sm.nodes_mut().set_position(node, position).unwrap();
            sm.nodes_mut()
                .set_scale(node, Vec3::splat(half_height * 0.03))
                .unwrap();
            sm.update_scene_graph();
            let cam = sm.active_camera_mut().unwrap();
            assert!(cam.set_perspective(fov, 0.01, depth * 1.1, [-0.3, 0.2]));
            sm.update_active_camera_aspect(aspect);
            let vp = sm.active_camera().unwrap().view_projection_matrix();
            let ndc = vp.project_point3(position);
            assert!((ndc.x - 0.96).abs() < 1e-5 && (ndc.y - 0.86).abs() < 1e-5);
            assert_eq!(sm.collect_visible_renderables().len(), 1);
            assert_eq!(sm.pick_entity_at_screen(0.98, 0.07).unwrap().entity, entity);
            assert!(sm.pick_entity_at_screen(0.5, 0.5).is_none());
            for (near, far) in [(0.01, depth * 0.8), (depth * 1.2, depth * 2.)] {
                assert!(sm.active_camera_mut().unwrap().set_perspective(
                    fov,
                    near,
                    far,
                    [-0.3, 0.2]
                ));
                assert!(sm.collect_visible_renderables().is_empty());
                assert!(sm.pick_entity_at_screen(0.98, 0.07).is_none());
            }
            let cam = sm.active_camera_mut().unwrap();
            assert!(cam.set_perspective(fov, 0.01, depth * 1.1, [0.; 2]));
            let lens = cam.projection;
            assert!(!cam.set_perspective(fov, 1., 0.1, [0.; 2]));
            assert!(!cam.set_perspective(f32::NAN, 0.1, 1., [0.; 2]));
            assert_eq!(cam.projection, lens);
            assert!(sm.collect_visible_renderables().is_empty());
        }
    }

    #[test]
    fn packed_lights_are_validated_before_replacing_the_scene() {
        let mut sm = SceneManager::new("Lights");
        assert!(sm.set_lights_packed(&[0., -2., 0., 1., 0.5, 0.3, 2., 0.]));
        assert_eq!(sm.lights()[0].direction, Vec3::NEG_Y);
        assert!(!sm.set_lights_packed(&[0.; 7]));
        assert!(!sm.set_lights_packed(&[0., 0., 0., 1., 1., 1., 1., 0.]));
        assert!(!sm.set_lights_packed(&[f32::NAN; 8]));
        assert_eq!(sm.lights()[0].intensity, 2.);
        assert!(sm.set_lights_packed(&[3., 4., 5., 0., 1., 1., 3., 42.]));
        let point = &sm.lights()[0];
        assert_eq!(point.light_type, LightType::Point { range: 42. });
        assert_eq!(point.position, Vec3::new(3., 4., 5.));
        assert!(sm.set_lights_packed(&[0.; 8]));
        assert_eq!(sm.lights()[0].light_type, LightType::Directional);
        assert!(sm.set_lights_packed(&[]));
        assert!(sm.lights().is_empty());
    }

    #[test]
    fn screen_raycast_picks_closest_entity() {
        let mut sm = SceneManager::new("PickTest");
        sm.create_camera("Cam", 16.0 / 9.0);
        let root = sm.root_scene_node();

        let near_node = sm.create_scene_node(root, "NearNode").unwrap();
        sm.nodes_mut()
            .set_position(near_node, Vec3::new(0.0, 0.0, 1.0))
            .unwrap();
        let near_entity = sm.create_entity("NearCube", MeshId(0), MaterialId(0));
        sm.attach_entity_to_node(near_entity, near_node).unwrap();

        let far_node = sm.create_scene_node(root, "FarNode").unwrap();
        sm.nodes_mut()
            .set_position(far_node, Vec3::new(0.0, 0.0, -3.0))
            .unwrap();
        let far_entity = sm.create_entity("FarCube", MeshId(0), MaterialId(0));
        sm.attach_entity_to_node(far_entity, far_node).unwrap();

        // Center of screen looks straight at the origin -> hits NearCube before FarCube.
        let hit = sm
            .pick_entity_at_screen(0.5, 0.5)
            .expect("expected center hit");
        assert_eq!(hit.name, "NearCube");
        assert_eq!(hit.entity, near_entity);

        // Far corner should miss both cubes.
        assert!(sm.pick_entity_at_screen(0.02, 0.02).is_none());
    }

    #[test]
    fn lod_levels_switch_mesh_by_camera_distance() {
        let mut sm = SceneManager::new("LodTest");
        sm.create_camera("Cam", 1.0);
        let root = sm.root_scene_node();
        let node = sm.create_scene_node(root, "LodProp").unwrap();
        let entity = sm.create_entity("Prop", MeshId(0), MaterialId(0));
        sm.attach_entity_to_node(entity, node).unwrap();
        sm.set_entity_lods(
            entity,
            vec![
                LodLevel {
                    max_distance: 10.0,
                    mesh_id: MeshId(0),
                },
                LodLevel {
                    max_distance: 30.0,
                    mesh_id: MeshId(1),
                },
                LodLevel {
                    max_distance: 100.0,
                    mesh_id: MeshId(2),
                },
            ],
        )
        .unwrap();

        sm.update_scene_graph();
        // Default camera at (0, 2, 6) -> distance ~6.32 -> LOD 0
        assert_eq!(sm.collect_visible_renderables()[0].mesh_id, MeshId(0));

        sm.active_camera_mut().unwrap().position = Vec3::new(0.0, 2.0, 20.0);
        assert_eq!(sm.collect_visible_renderables()[0].mesh_id, MeshId(1));

        sm.active_camera_mut().unwrap().position = Vec3::new(0.0, 2.0, 60.0);
        assert_eq!(sm.collect_visible_renderables()[0].mesh_id, MeshId(2));
    }

    #[test]
    fn destroy_node_subtree_removes_attached_entities_and_keeps_siblings() {
        let mut sm = SceneManager::new("RollbackTest");
        let root = sm.root_scene_node();
        let keep_node = sm.create_scene_node(root, "Keep").unwrap();
        let keep_ent = sm.create_entity("KeepEnt", MeshId(0), MaterialId(0));
        sm.attach_entity_to_node(keep_ent, keep_node).unwrap();

        let drop_parent = sm.create_scene_node(root, "DropParent").unwrap();
        let drop_child = sm.create_scene_node(drop_parent, "DropChild").unwrap();
        let drop_ent = sm.create_entity("DropEnt", MeshId(1), MaterialId(0));
        sm.attach_entity_to_node(drop_ent, drop_child).unwrap();

        sm.update_scene_graph();
        assert_eq!(sm.collect_renderables().len(), 2);

        let removed = sm.destroy_node_subtree(drop_parent).unwrap();
        assert_eq!(removed, 2);
        sm.update_scene_graph();
        let remaining = sm.collect_renderables();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].entity, keep_ent);
    }
}
