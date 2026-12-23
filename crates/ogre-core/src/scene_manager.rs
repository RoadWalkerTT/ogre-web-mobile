use crate::camera::{Camera, CameraHandle, ProjectionType};
use crate::entity::{Entity, EntityHandle, LodLevel, MaterialId, MeshId};
use crate::error::CoreError;
use crate::frustum::{Aabb, Frustum, Ray};
use crate::light::{Light, LightHandle};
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
    cameras: Vec<Option<Camera>>,
    camera_generations: Vec<u32>,
    lights: Vec<Light>,
    ambient_light: Vec3,
    active_camera: Option<CameraHandle>,
    frustum_culling_enabled: bool,
    last_culling_stats: CullingStats,
}

impl SceneManager {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            nodes: TransformStorage::new(),
            entities: Vec::new(),
            entity_generations: Vec::new(),
            cameras: Vec::new(),
            camera_generations: Vec::new(),
            lights: Vec::new(),
            ambient_light: Vec3::splat(0.15),
            active_camera: None,
            frustum_culling_enabled: true,
            last_culling_stats: CullingStats::default(),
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
        let destroyed_set: std::collections::HashSet<NodeHandle> =
            destroyed.iter().copied().collect();
        for (idx, slot) in self.entities.iter_mut().enumerate() {
            let should_remove = slot
                .as_ref()
                .and_then(|e| e.attached_node)
                .is_some_and(|n| destroyed_set.contains(&n));
            if should_remove {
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
        EntityHandle::new(index, 0)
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
                if let ProjectionType::Perspective {
                    aspect_ratio: ref mut ratio,
                    ..
                } = cam.projection
                {
                    *ratio = aspect_ratio.clamp(0.001, 100.0);
                }
            }
        }
    }

    pub fn create_light(&mut self, light: Light) -> LightHandle {
        let index = self.lights.len() as u32;
        self.lights.push(light);
        LightHandle::new(index, 0)
    }

    pub fn lights(&self) -> &[Light] {
        &self.lights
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

            if let Some(ref f) = frustum {
                let world_aabb = entity.local_bounds.transform(world_matrix);
                if !f.intersects_aabb(&world_aabb) {
                    culled += 1;
                    continue;
                }
            }

            let resolved_mesh = if !entity.lod_levels.is_empty() {
                if let Some(cp) = cam_pos {
                    let world_pos = world_matrix.transform_point3(Vec3::ZERO);
                    let dist = cp.distance(world_pos);
                    entity
                        .lod_levels
                        .iter()
                        .find(|lvl| dist <= lvl.max_distance)
                        .or_else(|| entity.lod_levels.last())
                        .map(|lvl| lvl.mesh_id)
                        .unwrap_or(entity.mesh_id)
                } else {
                    entity.mesh_id
                }
            } else {
                entity.mesh_id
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
        let ray = self.active_camera()?.screen_point_to_ray(norm_x, norm_y);
        self.pick_entity_by_ray(ray)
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
