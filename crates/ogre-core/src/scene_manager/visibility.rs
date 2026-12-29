//! Re-evaluate only moved entities when a retained draw list is still valid.
//! The renderer keeps its sorted order, including ties between equal draw keys.
use super::*;

#[derive(Default, Debug)]
pub(super) struct VisibilityIndex {
    key: Option<ViewKey>,
    // Intrusive per-node lists cover multiple submeshes on a single node.
    heads: Vec<usize>,
    next: Vec<usize>,
    sorted_row: Vec<usize>,
    rebuilt_at: Option<u64>,
    pending: Vec<u32>,
}

#[derive(Debug, PartialEq)]
struct ViewKey {
    view_projection: Mat4,
    position: Vec3,
    culling: bool,
    world_revision: u64,
}

const ABSENT: usize = usize::MAX;
const MOVED: usize = ABSENT - 1;

enum Refresh {
    Reuse,
    Rebuild,
    Membership,
}

impl VisibilityIndex {
    pub(super) fn invalidate(&mut self) {
        self.key = None;
        self.rebuilt_at = None;
        self.heads.clear();
    }
}

impl SceneManager {
    fn view_key(&self) -> Option<ViewKey> {
        let camera = self.active_camera()?;
        Some(ViewKey {
            view_projection: camera.view_projection_matrix(),
            position: camera.position,
            culling: self.frustum_culling_enabled,
            world_revision: self.nodes.world_revision(),
        })
    }

    /// Mark a freshly extracted and sorted visibility list as the retained frame.
    /// Call only after successful submission. Its row map is built lazily so a
    /// continuously moving camera never pays to construct an unused index.
    pub fn retain_visible_frame(&mut self) {
        // A sparse membership rebuild only reordered rows. The node-to-entity
        // links remain valid unless an edit occurred before presentation.
        let index = &mut self.visibility_index;
        if index.rebuilt_at.take() != Some(self.nodes.world_revision()) {
            index.heads.clear();
        }
        index.sorted_row.clear();
        self.visibility_index.key = self.view_key();
    }

    /// Update the scene graph. Return true only if the supplied last retained
    /// frame can be reused by replacing the returned rows' world matrices.
    /// A false result requires a full visible extraction. The caller must not
    /// publish the replacements to pickers before a successful submission.
    pub fn refresh_visible_frame(
        &mut self,
        sorted: &[RenderableInstance],
        replacements: &mut Vec<(usize, Mat4)>,
    ) -> bool {
        matches!(self.refresh(sorted, replacements), Refresh::Reuse)
    }

    /// Update transforms and visibility for a previously retained frame. Returns
    /// a new, unsorted list when the caller must rebuild the queue, or None to
    /// update only the supplied rows. As with refresh_visible_frame, keep the
    /// previously submitted list immutable until presentation succeeds.
    pub fn refresh_or_collect_visible_frame(
        &mut self,
        sorted: &[RenderableInstance],
        replacements: &mut Vec<(usize, Mat4)>,
    ) -> Option<Vec<RenderableInstance>> {
        let rebuilt = match self.refresh(sorted, replacements) {
            Refresh::Reuse => return None,
            Refresh::Rebuild => self.collect_visible_renderables(),
            Refresh::Membership => self.collect_changed_membership(sorted),
        };
        replacements.clear();
        Some(rebuilt)
    }

    fn refresh(
        &mut self,
        sorted: &[RenderableInstance],
        replacements: &mut Vec<(usize, Mat4)>,
    ) -> Refresh {
        replacements.clear();
        let index = &mut self.visibility_index;
        let Some(view) = index.key.take() else {
            self.update_scene_graph();
            return Refresh::Rebuild;
        };
        let pending = self.nodes.pending_updates();
        // A dense change is cheaper in the regular linear pass. The revision
        // also detects propagation outside this method (e.g. legacy raycasts).
        if sorted.len() != self.last_culling_stats.visible_entities
            || pending.len() > self.entities.len() / 2 + 16
            || self.view_key().as_ref() != Some(&view)
        {
            self.update_scene_graph();
            return Refresh::Rebuild;
        }
        let index = &mut self.visibility_index;
        if !pending.is_empty() {
            if index.heads.is_empty() {
                index.heads.resize(self.nodes.slot_count(), ABSENT);
                index.next.clear();
                index.next.resize(self.entities.len(), ABSENT);
                for (i, e) in self.entities.iter().enumerate() {
                    let Some(e) = e.as_ref().filter(|e| e.visible) else {
                        continue;
                    };
                    let Some(node) = e.attached_node.filter(|&h| self.nodes.is_valid(h)) else {
                        continue;
                    };
                    let head = &mut index.heads[node.index() as usize];
                    index.next[i] = *head;
                    *head = i;
                }
            }
            if index.sorted_row.is_empty() {
                index.sorted_row.resize(self.entities.len(), ABSENT);
                for (row, item) in sorted.iter().enumerate() {
                    let Some(slot) = index.sorted_row.get_mut(item.entity.index() as usize) else {
                        self.update_scene_graph();
                        return Refresh::Rebuild;
                    };
                    if *slot != ABSENT
                        || item.entity.generation()
                            != self.entity_generations[item.entity.index() as usize]
                    {
                        self.update_scene_graph();
                        return Refresh::Rebuild;
                    }
                    *slot = row;
                }
            }
            index.pending.clear();
            index.pending.extend_from_slice(pending);
            self.nodes.update_world_transforms();
            let frustum = view
                .culling
                .then(|| Frustum::from_view_projection(view.view_projection));
            for &slot in &index.pending {
                let mut i = index.heads.get(slot as usize).copied().unwrap_or(ABSENT);
                while i != ABSENT {
                    let entity = self.entities[i].as_ref().expect("indexed live entity");
                    let node = entity.attached_node.expect("indexed attachment");
                    let Ok(world) = self.nodes.world_matrix(node) else {
                        return Refresh::Rebuild;
                    };
                    let mesh = visible_mesh(entity, world, frustum.as_ref(), Some(view.position));
                    let row = index.sorted_row[i];
                    match (mesh, sorted.get(row)) {
                        (None, None) => {}
                        (Some(mesh), Some(old))
                            if old.mesh_id == mesh && old.entity.index() as usize == i =>
                        {
                            replacements.push((row, world));
                        }
                        // Entering/leaving the frustum or changing LOD can
                        // affect every later draw offset and equal-key tie.
                        (_, Some(old)) if old.entity.index() as usize != i => {
                            return Refresh::Rebuild;
                        }
                        _ => return Refresh::Membership,
                    }
                    i = index.next[i];
                }
            }
        }
        index.key = Some(ViewKey {
            world_revision: self.nodes.world_revision(),
            ..view
        });
        Refresh::Reuse
    }

    // The camera, live entities and draw properties are unchanged. A few
    // movers crossed a frustum or LOD boundary. Preserve extraction order so
    // equal-key ties sort exactly as in a full scan, but only retest movers.
    fn collect_changed_membership(
        &mut self,
        sorted: &[RenderableInstance],
    ) -> Vec<RenderableInstance> {
        let camera = self.active_camera().expect("retained camera");
        let position = camera.position;
        let frustum = self
            .frustum_culling_enabled
            .then(|| Frustum::from_view_projection(camera.view_projection_matrix()));
        let index = &mut self.visibility_index;
        for &node in &index.pending {
            let mut i = index.heads.get(node as usize).copied().unwrap_or(ABSENT);
            while i != ABSENT {
                index.sorted_row[i] = MOVED;
                i = index.next[i];
            }
        }
        let mut out = Vec::with_capacity(sorted.len() + index.pending.len());
        for (i, &row) in index.sorted_row.iter().enumerate() {
            if row == ABSENT {
                continue;
            }
            if row != MOVED {
                out.push(sorted[row]);
                continue;
            }
            let entity = self.entities[i].as_ref().expect("indexed live entity");
            let node = entity.attached_node.expect("indexed attachment");
            let Ok(world) = self.nodes.world_matrix(node) else {
                return self.collect_visible_renderables();
            };
            if let Some(mesh_id) = visible_mesh(entity, world, frustum.as_ref(), Some(position)) {
                out.push(RenderableInstance {
                    entity: EntityHandle::new(i as u32, self.entity_generations[i]),
                    mesh_id,
                    material_id: entity.material_id,
                    world_matrix: world,
                    skin_index: entity.skin_index.unwrap_or(0),
                    cast_shadows: entity.cast_shadows,
                });
            }
        }
        if out.len() > self.last_culling_stats.total_entities {
            return self.collect_visible_renderables();
        }
        index.rebuilt_at = Some(self.nodes.world_revision());
        let stats = &mut self.last_culling_stats;
        stats.visible_entities = out.len();
        stats.culled_entities = stats.total_entities - out.len();
        out
    }

    /// Call when a retained queue was edited but the frame was not submitted.
    pub fn invalidate_visible_frame(&mut self) {
        self.visibility_index.invalidate();
    }
}

// Shared by full extraction and incremental updates to ensure identical
// frustum, camera-distance threshold and fallback behavior.
pub(super) fn visible_mesh(
    entity: &Entity,
    world_matrix: Mat4,
    frustum: Option<&Frustum>,
    cam_pos: Option<Vec3>,
) -> Option<MeshId> {
    if let Some(f) = frustum {
        let world_aabb = entity.local_bounds.transform(world_matrix);
        if !f.intersects_aabb(&world_aabb) {
            return None;
        }
    }
    if !entity.lod_levels.is_empty() {
        if let Some(cp) = cam_pos {
            let world_pos = world_matrix.transform_point3(Vec3::ZERO);
            let dist = cp.distance(world_pos);
            return entity
                .lod_levels
                .iter()
                .find(|lvl| dist <= lvl.max_distance)
                .or_else(|| entity.lod_levels.last())
                .map(|lvl| lvl.mesh_id);
        }
    }
    Some(entity.mesh_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::LodLevel;

    fn snapshot(scene: &mut SceneManager) -> Vec<RenderableInstance> {
        scene.update_scene_graph();
        let rows = scene.collect_visible_renderables();
        scene.retain_visible_frame();
        rows
    }

    #[test]
    fn sparse_visibility_handles_parent_edits_reparenting_and_preflushed_rays() {
        let mut sm = SceneManager::new("park");
        sm.create_camera("main", 1.);
        let root = sm.root_scene_node();
        let p = sm.create_scene_node(root, "group").unwrap();
        let child = sm.create_scene_node(p, "model").unwrap();
        for i in 0..2 {
            let e = sm.create_entity("part", MeshId(i), MaterialId(i));
            sm.attach_entity_to_node(e, child).unwrap();
        }
        let mut rows = snapshot(&mut sm);
        rows.reverse();
        let mut diff = vec![];
        sm.nodes_mut().set_position(p, Vec3::X).unwrap();
        assert!(sm.refresh_visible_frame(&rows, &mut diff));
        assert_eq!(diff.len(), 2);
        assert!(diff.iter().all(|(_, m)| m.w_axis.truncate() == Vec3::X));
        sm.nodes_mut().set_position(p, Vec3::X).unwrap();
        assert!(sm.refresh_visible_frame(&rows, &mut diff));
        assert!(diff.is_empty());
        sm.nodes_mut().set_parent(child, root).unwrap();
        assert!(sm.refresh_visible_frame(&rows, &mut diff));
        assert_eq!(diff.len(), 2);
        assert!(diff.iter().all(|(_, m)| m.w_axis.truncate() == Vec3::ZERO));
        sm.nodes_mut().set_position(child, Vec3::X).unwrap();
        sm.pick_entity_at_screen(0.5, 0.5);
        assert!(!sm.refresh_visible_frame(&rows, &mut diff));
        let rows = snapshot(&mut sm);
        sm.nodes_mut().set_position(child, Vec3::X * 200.).unwrap();
        assert!(!sm.refresh_visible_frame(&rows, &mut diff));
        let rows = snapshot(&mut sm);
        assert!(rows.is_empty());
        sm.nodes_mut().set_position(child, Vec3::X * 250.).unwrap();
        assert!(sm.refresh_visible_frame(&rows, &mut diff));
        assert!(diff.is_empty());
        sm.nodes_mut().set_position(child, Vec3::ZERO).unwrap();
        assert!(!sm.refresh_visible_frame(&rows, &mut diff));
        assert_eq!(snapshot(&mut sm).len(), 2);
    }

    #[test]
    fn boundary_crossings_match_full_extraction_including_draw_ties_and_lods() {
        let mut scene = SceneManager::new("park");
        scene.create_camera("main", 1.);
        let root = scene.root_scene_node();
        let group = scene.create_scene_node(root, "car").unwrap();
        let seated = scene.create_scene_node(group, "guest").unwrap();
        let other = scene.create_scene_node(root, "another car").unwrap();
        let mut lod = None;
        for i in 0..40 {
            let node = match i {
                1 => group,
                2 | 13 => seated,
                11 => other,
                _ => scene.create_scene_node(root, "scenery").unwrap(),
            };
            let e = scene.create_entity("model", MeshId(1), MaterialId(i % 3));
            scene.attach_entity_to_node(e, node).unwrap();
            if i == 2 {
                lod = Some(e);
                scene
                    .set_entity_lods(
                        e,
                        vec![
                            LodLevel {
                                mesh_id: MeshId(1),
                                max_distance: 7.,
                            },
                            LodLevel {
                                mesh_id: MeshId(2),
                                max_distance: 20.,
                            },
                        ],
                    )
                    .unwrap();
            }
            if i == 5 {
                scene
                    .update_instances(&[e.to_u64()], &[], false, &[], &[0])
                    .unwrap();
            }
            if i == 14 {
                scene.destroy_node_subtree(node).unwrap();
            }
        }

        let mut rows = snapshot(&mut scene);
        let mut changes = vec![];
        for (step, x) in [100., 0., 0., 100., 0.].into_iter().enumerate() {
            rows.reverse(); // previous draw order is different from entity order
            scene.nodes_mut().set_position(group, Vec3::X * x).unwrap();
            scene
                .nodes_mut()
                .set_position(other, Vec3::X * (100. - x))
                .unwrap();
            let z = if step == 2 { -3. } else { 0. };
            scene.nodes_mut().set_position(seated, Vec3::Z * z).unwrap();
            let updated = scene
                .refresh_or_collect_visible_frame(&rows, &mut changes)
                .unwrap();
            assert!(changes.is_empty());
            assert!(scene.visibility_index.rebuilt_at.is_some());
            let stats = scene.last_culling_stats();
            let full = scene.collect_visible_renderables();
            assert_eq!(stats, scene.last_culling_stats());
            assert_eq!(updated.len(), full.len());
            for (a, b) in updated.iter().zip(&full) {
                assert_eq!(a.entity, b.entity);
                assert_eq!(a.mesh_id, b.mesh_id);
                assert_eq!(a.material_id, b.material_id);
                assert_eq!(a.world_matrix, b.world_matrix);
                assert_eq!(a.skin_index, b.skin_index);
                assert_eq!(a.cast_shadows, b.cast_shadows);
            }
            if step == 2 {
                assert!(updated
                    .iter()
                    .any(|r| Some(r.entity) == lod && r.mesh_id == MeshId(2)));
            }
            scene.retain_visible_frame();
            assert!(!scene.visibility_index.heads.is_empty());
            rows = updated;
        }
        // Skip a submission and then change the retained hierarchy. Both need
        // full extraction, irrespective of the prior sparse membership state.
        scene.invalidate_visible_frame();
        assert!(scene
            .refresh_or_collect_visible_frame(&rows, &mut changes)
            .is_some());
        scene.retain_visible_frame();
        scene.destroy_node_subtree(group).unwrap();
        let fresh = scene
            .refresh_or_collect_visible_frame(&rows, &mut changes)
            .unwrap();
        assert!(fresh.iter().all(|r| Some(r.entity) != lod));
    }

    #[test]
    fn retained_order_rejects_changes_to_draw_keys_and_membership() {
        let mut sm = SceneManager::new("park");
        sm.create_camera("main", 1.);
        let child = sm.create_scene_node(sm.root_scene_node(), "model").unwrap();
        let e = sm.create_entity("moving", MeshId(1), MaterialId(0));
        sm.attach_entity_to_node(e, child).unwrap();
        sm.set_entity_lods(
            e,
            vec![
                LodLevel {
                    mesh_id: MeshId(1),
                    max_distance: 7.,
                },
                LodLevel {
                    mesh_id: MeshId(2),
                    max_distance: 80.,
                },
            ],
        )
        .unwrap();
        let mut diff = Vec::new();
        macro_rules! rebuild {
            ($mutation:expr) => {{
                let before = snapshot(&mut sm);
                $mutation;
                assert!(
                    !sm.refresh_visible_frame(&before, &mut diff),
                    stringify!($mutation)
                );
            }};
        }
        rebuild!(sm.nodes_mut().set_position(child, -Vec3::Z * 3.).unwrap());
        assert_eq!(snapshot(&mut sm)[0].mesh_id, MeshId(2));
        rebuild!(sm.set_entity_material(e, MaterialId(2)).unwrap());
        rebuild!(sm.set_entity_skin(e, Some(1)).unwrap());
        rebuild!(sm.set_entity_cast_shadows(e, false).unwrap());
        rebuild!(sm
            .update_instances(&[e.to_u64()], &[], false, &[3], &[])
            .unwrap());
        rebuild!(sm
            .update_instances(&[e.to_u64()], &[], false, &[], &[0])
            .unwrap());
        rebuild!(sm
            .update_instances(&[e.to_u64()], &[], false, &[], &[1])
            .unwrap());
        rebuild!(sm.set_frustum_culling_enabled(false));
        rebuild!(sm.update_active_camera_aspect(1.5));
        rebuild!(sm.active_camera_mut().unwrap().position = Vec3::Y + Vec3::Z);
        rebuild!(sm.destroy_node_subtree(child).unwrap());
        assert!(snapshot(&mut sm).is_empty());
    }
}
