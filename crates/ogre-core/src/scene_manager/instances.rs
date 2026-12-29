//! Sparse, atomic scene edits keyed by entity generation, independent of the
//! order in which the renderer packs surviving instances into draw batches.
use super::{EntityHandle, MaterialId, SceneManager};
use crate::{EulerRot, Quat, Vec3};
use std::collections::HashSet;

impl SceneManager {
    /// Apply parallel columns to a sparse list of distinct live entity handles.
    /// Empty columns preserve the previous property. Transform rows are local
    /// XYZ, then either pitch/yaw/roll (radians) or XYZW, then XYZ scale.
    /// An attached node can appear only once when transforms are present.
    /// Visibility affects drawing, shadows and picking. Bounds use the new
    /// transform on the next scene graph update, including descendants.
    pub fn update_instances(
        &mut self,
        handles: &[u64],
        transforms: &[f32],
        euler: bool,
        materials: &[u32],
        visibility: &[u8],
    ) -> Result<usize, &'static str> {
        let n = handles.len();
        let width = if euler { 9 } else { 10 };
        let move_nodes = !transforms.is_empty();
        if (move_nodes && n.checked_mul(width) != Some(transforms.len()))
            || (!materials.is_empty() && materials.len() != n)
            || (!visibility.is_empty() && visibility.len() != n)
            || visibility.iter().any(|&value| value > 1)
        {
            return Err("invalid instance column length or visibility flag");
        }
        if n == 0 {
            return Ok(0);
        }
        if n > self.entities.len() {
            return Err("invalid or expired instance handles");
        }

        // Validate everything before mutating any node. Each entity has one
        // attached node, so distinct nodes also imply distinct entities.
        let mut seen = HashSet::with_capacity(n);
        let mut poses = Vec::new();
        if move_nodes {
            poses.reserve_exact(n);
        }
        for (i, &raw) in handles.iter().enumerate() {
            let handle = EntityHandle::from_u64(raw);
            let index = handle.index() as usize;
            let Some(entity) = self.entities.get(index).and_then(Option::as_ref) else {
                return Err("invalid or expired instance handle");
            };
            if self.entity_generations[index] != handle.generation() {
                return Err("invalid or expired instance handle");
            }
            if !move_nodes {
                if !seen.insert(raw) {
                    return Err("duplicate instance handle");
                }
                continue;
            }
            let node = entity
                .attached_node
                .filter(|&id| self.nodes.is_valid(id))
                .ok_or("an instance transform requires a live scene node")?;
            if !seen.insert(node.to_u64()) {
                return Err("duplicate instance transform for a scene node");
            }
            let row = &transforms[i * width..(i + 1) * width];
            let q = if euler {
                Quat::from_euler(EulerRot::YXZ, row[4], row[3], row[5])
            } else {
                Quat::from_slice(&row[3..7])
            };
            if !row.iter().all(|n| n.is_finite()) || !q.length_squared().is_normal() {
                return Err("expected finite instance transforms and a normalizable rotation");
            }
            poses.push((
                node,
                Vec3::from_slice(row),
                q.normalize(),
                Vec3::from_slice(&row[width - 3..]),
            ));
        }

        let mut changed = 0;
        for (i, &raw) in handles.iter().enumerate() {
            let index = EntityHandle::from_u64(raw).index() as usize;
            let entity = self.entities[index].as_mut().expect("validated instance");
            let mut dirty = false;
            if let Some(&(node, position, rotation, scale)) = poses.get(i) {
                dirty = self
                    .nodes
                    .set_instance_transform(node, position, rotation, scale);
            }
            if let Some(&material) = materials.get(i) {
                if entity.material_id.0 != material {
                    self.visibility_index.invalidate();
                    dirty = true;
                }
                entity.material_id = MaterialId(material);
            }
            if let Some(&visible) = visibility.get(i) {
                if entity.visible != (visible != 0) {
                    self.visibility_index.invalidate();
                    dirty = true;
                }
                entity.visible = visible != 0;
            }
            changed += usize::from(dirty);
        }
        Ok(changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MeshId, Ray};

    #[test]
    fn sparse_edits_preserve_ids_and_update_bounds_and_visibility() {
        let mut sm = SceneManager::new("instances");
        let parent = sm
            .create_scene_node(sm.root_scene_node(), "parent")
            .unwrap();
        let mut ids = Vec::new();
        for i in 0..5 {
            let node = sm.create_scene_node(parent, "part").unwrap();
            sm.nodes_mut()
                .set_position(node, Vec3::X * (i + 2) as f32)
                .unwrap();
            let entity = sm.create_entity("part", MeshId(0), MaterialId(0));
            sm.attach_entity_to_node(entity, node).unwrap();
            ids.push(entity.to_u64());
        }
        sm.update_scene_graph();
        let handles = [ids[4], ids[1]];
        let poses = [
            0., 0., 0., 0.1, 0.2, 0.3, 1., 1., 1., 0., 0., 2., 0., 0., 0., 2., 1., 1.,
        ];
        for edits in [2, 0] {
            assert_eq!(
                sm.update_instances(&handles, &poses, true, &[3, 8], &[1, 0]),
                Ok(edits)
            );
            assert_eq!(sm.update_scene_graph(), edits);
        }
        let visible = sm.collect_visible_renderables();
        assert_eq!(visible.len(), 4);
        let moved = visible
            .iter()
            .find(|item| item.entity.to_u64() == handles[0])
            .unwrap();
        assert_eq!(moved.material_id, MaterialId(3));
        assert_eq!(
            moved.world_matrix,
            crate::Mat4::from_quat(Quat::from_euler(EulerRot::YXZ, 0.2, 0.1, 0.3).normalize())
        );
        let ray = Ray {
            origin: Vec3::Z * 6.,
            direction: Vec3::NEG_Z,
        };
        assert_eq!(
            sm.pick_entity_by_ray(ray).unwrap().entity.to_u64(),
            handles[0]
        );
        assert_eq!(
            sm.update_instances(&handles, &[], false, &[], &[0, 1]),
            Ok(2)
        );
        assert_eq!(
            sm.pick_entity_by_ray(ray).unwrap().entity.to_u64(),
            handles[1]
        );
        assert_eq!(sm.update_scene_graph(), 0);
    }

    #[test]
    fn invalid_or_stale_rows_never_partially_change_the_scene() {
        let mut sm = SceneManager::new("instances");
        let root = sm.root_scene_node();
        let insert = |sm: &mut SceneManager| {
            let node = sm.create_scene_node(root, "item").unwrap();
            let entity = sm.create_entity("item", MeshId(0), MaterialId(0));
            sm.attach_entity_to_node(entity, node).unwrap();
            (node, entity.to_u64())
        };
        let (first, a) = insert(&mut sm);
        let (second, b) = insert(&mut sm);
        let good = [1., 2., 3., 0., 0., 0., 2., 1., 1., 1.];
        let mut rows = [good, good].concat();
        rows[16] = 0.;
        assert!(sm
            .update_instances(&[a, b], &rows, false, &[4, 5], &[0, 0])
            .is_err());
        assert!(sm
            .update_instances(&[a, a], &[], false, &[5, 4], &[])
            .is_err());
        assert!(sm
            .update_instances(&[a, b], &[], false, &[], &[0, 2])
            .is_err());
        assert!(sm.update_instances(&[a, b], &[], false, &[1], &[]).is_err());
        sm.destroy_node_subtree(second).unwrap();
        let _ = insert(&mut sm);
        assert!(sm
            .update_instances(&[a, b], &[], false, &[4, 5], &[0, 0])
            .is_err());
        assert_eq!(sm.nodes().local_position(first).unwrap(), Vec3::ZERO);
        assert_eq!(sm.collect_renderables().len(), 2);
        assert_eq!(sm.collect_renderables()[0].material_id, MaterialId(0));
        assert_eq!(sm.update_instances(&[a], &good, false, &[], &[]), Ok(1));
        assert_eq!(
            sm.nodes().local_position(first).unwrap(),
            Vec3::new(1., 2., 3.)
        );
    }
}
