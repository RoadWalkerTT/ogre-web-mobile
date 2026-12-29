use crate::error::CoreError;
use crate::handle::Handle;
use crate::math::{Mat4, Quat, Vec3};

#[derive(Debug)]
pub struct SceneNodeTag;

/// Opaque generational handle referencing a node in [`TransformStorage`].
pub type NodeHandle = Handle<SceneNodeTag>;

/// Validation failures for an atomic transform batch.
#[derive(Debug, thiserror::Error)]
pub enum TransformBatchError {
    #[error("expected ten TRS floats per node handle")]
    InvalidLength,
    #[error("invalid transform in row {0}: expected finite values and a normalizable quaternion")]
    InvalidTransform(usize),
    #[error(transparent)]
    InvalidHandle(#[from] CoreError),
}

/// Structure-of-Arrays (SoA) transform storage inspired by Ogre-Next DOD architecture.
///
/// Index `0` is permanently reserved as the root scene node.
#[derive(Debug)]
pub struct TransformStorage {
    names: Vec<String>,
    generations: Vec<u32>,
    alive: Vec<bool>,
    parents: Vec<Option<u32>>,
    children: Vec<Vec<u32>>,
    // Each non-root slot knows its offset in the parent's child list for O(1) unlink.
    sibling_offsets: Vec<usize>,
    local_positions: Vec<Vec3>,
    local_rotations: Vec<Quat>,
    local_scales: Vec<Vec3>,
    world_matrices: Vec<Mat4>,
    dirty: Vec<bool>,
    dirty_queue: Vec<u32>,
    world_revision: u64,
    ancestor_chain: Vec<usize>,
    free_list: Vec<u32>,
}

impl Default for TransformStorage {
    fn default() -> Self {
        Self::new()
    }
}

impl TransformStorage {
    pub fn new() -> Self {
        let mut storage = Self {
            names: Vec::with_capacity(64),
            generations: Vec::with_capacity(64),
            alive: Vec::with_capacity(64),
            parents: Vec::with_capacity(64),
            children: Vec::with_capacity(64),
            sibling_offsets: Vec::with_capacity(64),
            local_positions: Vec::with_capacity(64),
            local_rotations: Vec::with_capacity(64),
            local_scales: Vec::with_capacity(64),
            world_matrices: Vec::with_capacity(64),
            dirty: Vec::with_capacity(64),
            dirty_queue: Vec::with_capacity(64),
            world_revision: 0,
            ancestor_chain: Vec::new(),
            free_list: Vec::new(),
        };
        storage.push_slot("RootSceneNode".to_string(), None);
        storage
    }

    pub const fn root_handle(&self) -> NodeHandle {
        NodeHandle::new(0, 0)
    }

    pub fn is_valid(&self, handle: NodeHandle) -> bool {
        let idx = handle.index() as usize;
        idx < self.alive.len() && self.alive[idx] && self.generations[idx] == handle.generation()
    }

    fn validate(&self, handle: NodeHandle) -> Result<usize, CoreError> {
        if self.is_valid(handle) {
            Ok(handle.index() as usize)
        } else {
            Err(CoreError::InvalidNodeHandle {
                index: handle.index(),
                generation: handle.generation(),
            })
        }
    }

    fn push_slot(&mut self, name: String, parent: Option<u32>) -> NodeHandle {
        let index = self.names.len() as u32;
        self.names.push(name);
        self.generations.push(0);
        self.alive.push(true);
        self.parents.push(None);
        self.children.push(Vec::new());
        self.sibling_offsets.push(0);
        if let Some(parent) = parent {
            self.link(index, parent);
        }
        self.local_positions.push(Vec3::ZERO);
        self.local_rotations.push(Quat::IDENTITY);
        self.local_scales.push(Vec3::ONE);
        self.world_matrices.push(Mat4::IDENTITY);
        self.dirty.push(true);
        self.dirty_queue.push(index);
        NodeHandle::new(index, 0)
    }

    fn link(&mut self, child: u32, parent: u32) {
        self.parents[child as usize] = Some(parent);
        let siblings = &mut self.children[parent as usize];
        self.sibling_offsets[child as usize] = siblings.len();
        siblings.push(child);
    }

    fn unlink(&mut self, child: usize) {
        let parent = self.parents[child].take().expect("non-root node");
        let siblings = &mut self.children[parent as usize];
        let offset = self.sibling_offsets[child];
        siblings.swap_remove(offset);
        if let Some(&moved) = siblings.get(offset) {
            self.sibling_offsets[moved as usize] = offset;
        }
    }

    fn retire(&mut self, idx: usize) {
        self.world_revision = self.world_revision.wrapping_add(1);
        self.alive[idx] = false;
        self.parents[idx] = None;
        self.generations[idx] = self.generations[idx].wrapping_add(1);
        self.free_list.push(idx as u32);
        // Keep a queued slot's dirty bit until the next flush. Reusing a slot
        // before then reuses its existing entry, even across many generations.
    }

    pub fn create_child(
        &mut self,
        parent: NodeHandle,
        name: impl Into<String>,
    ) -> Result<NodeHandle, CoreError> {
        let parent_idx = self.validate(parent)? as u32;
        let name = name.into();

        if let Some(reused_idx) = self.free_list.pop() {
            let idx = reused_idx as usize;
            let gen = self.generations[idx];
            self.names[idx] = name;
            self.alive[idx] = true;
            self.link(reused_idx, parent_idx);
            self.local_positions[idx] = Vec3::ZERO;
            self.local_rotations[idx] = Quat::IDENTITY;
            self.local_scales[idx] = Vec3::ONE;
            self.world_matrices[idx] = Mat4::IDENTITY;
            self.mark_subtree_dirty(reused_idx);
            Ok(NodeHandle::new(reused_idx, gen))
        } else {
            Ok(self.push_slot(name, Some(parent_idx)))
        }
    }

    pub fn destroy_node(&mut self, handle: NodeHandle) -> Result<(), CoreError> {
        let idx = self.validate(handle)?;
        if idx == 0 {
            return Err(CoreError::RootNodeImmutable);
        }

        self.unlink(idx);
        while let Some(child) = self.children[idx].pop() {
            self.link(child, 0);
            self.mark_subtree_dirty(child);
        }
        self.retire(idx);
        Ok(())
    }

    /// Destroys `handle` and every descendant node iteratively without reparenting to root.
    /// Returns all destroyed [`NodeHandle`]s so callers can detach/remove associated entities.
    pub fn destroy_subtree(&mut self, handle: NodeHandle) -> Result<Vec<NodeHandle>, CoreError> {
        let root_idx = self.validate(handle)?;
        if root_idx == 0 {
            return Err(CoreError::RootNodeImmutable);
        }

        self.unlink(root_idx);
        let mut stack = vec![root_idx as u32];
        let mut destroyed = Vec::new();
        while let Some(curr) = stack.pop() {
            let idx = curr as usize;
            destroyed.push(NodeHandle::new(curr, self.generations[idx]));
            stack.append(&mut self.children[idx]);
            self.retire(idx);
        }
        Ok(destroyed)
    }

    pub fn set_parent(
        &mut self,
        child: NodeHandle,
        new_parent: NodeHandle,
    ) -> Result<(), CoreError> {
        let child_idx = self.validate(child)?;
        let parent_idx = self.validate(new_parent)?;
        if child_idx == 0 {
            return Err(CoreError::RootNodeImmutable);
        }

        if self.parents[child_idx] == Some(parent_idx as u32) {
            return Ok(());
        }

        // Cycle check by walking ancestor chain of new_parent.
        let mut cursor = Some(parent_idx as u32);
        while let Some(curr) = cursor {
            if curr == child_idx as u32 {
                return Err(CoreError::CyclicHierarchy {
                    child: child_idx as u32,
                    parent: parent_idx as u32,
                });
            }
            cursor = self.parents[curr as usize];
        }

        self.unlink(child_idx);
        self.link(child_idx as u32, parent_idx as u32);
        self.mark_subtree_dirty(child_idx as u32);
        Ok(())
    }

    /// Set packed local positions, XYZW quaternions and scales in one batch.
    /// Handles include the generation in their high 32 bits. All rows are
    /// validated before any write. The last row wins for duplicate handles.
    pub fn set_transforms(
        &mut self,
        handles: &[u64],
        transforms: &[f32],
    ) -> Result<(), TransformBatchError> {
        if handles.len().checked_mul(10) != Some(transforms.len()) {
            return Err(TransformBatchError::InvalidLength);
        }
        let rows = handles.iter().zip(transforms.chunks_exact(10));
        for (i, (&raw, row)) in rows.clone().enumerate() {
            self.validate(NodeHandle::from_u64(raw))?;
            let norm2 = Quat::from_slice(&row[3..7]).length_squared();
            if !row.iter().all(|v| v.is_finite()) || !norm2.is_normal() {
                return Err(TransformBatchError::InvalidTransform(i));
            }
        }
        for (&raw, row) in rows {
            self.set_instance_transform(
                NodeHandle::from_u64(raw),
                Vec3::from_slice(row),
                Quat::from_slice(&row[3..7]).normalize(),
                Vec3::from_slice(&row[7..]),
            );
        }
        Ok(())
    }

    /// Apply a prevalidated row from the scene manager's atomic instance batch.
    pub(crate) fn set_instance_transform(
        &mut self,
        handle: NodeHandle,
        position: Vec3,
        rotation: Quat,
        scale: Vec3,
    ) -> bool {
        debug_assert!(self.is_valid(handle));
        let idx = handle.index() as usize;
        if self.local_positions[idx] == position
            && self.local_rotations[idx] == rotation
            && self.local_scales[idx] == scale
        {
            return false;
        }
        self.local_positions[idx] = position;
        self.local_rotations[idx] = rotation;
        self.local_scales[idx] = scale;
        self.mark_subtree_dirty(handle.index());
        true
    }

    pub fn set_position(&mut self, handle: NodeHandle, position: Vec3) -> Result<(), CoreError> {
        let idx = self.validate(handle)?;
        if self.local_positions[idx] != position {
            self.local_positions[idx] = position;
            self.mark_subtree_dirty(idx as u32);
        }
        Ok(())
    }

    pub fn translate(&mut self, handle: NodeHandle, delta: Vec3) -> Result<(), CoreError> {
        let idx = self.validate(handle)?;
        self.local_positions[idx] += delta;
        self.mark_subtree_dirty(idx as u32);
        Ok(())
    }

    pub fn set_rotation(&mut self, handle: NodeHandle, rotation: Quat) -> Result<(), CoreError> {
        let idx = self.validate(handle)?;
        let rotation = rotation.normalize();
        if self.local_rotations[idx] != rotation {
            self.local_rotations[idx] = rotation;
            self.mark_subtree_dirty(idx as u32);
        }
        Ok(())
    }

    pub fn rotate(&mut self, handle: NodeHandle, delta: Quat) -> Result<(), CoreError> {
        let idx = self.validate(handle)?;
        self.local_rotations[idx] = (self.local_rotations[idx] * delta).normalize();
        self.mark_subtree_dirty(idx as u32);
        Ok(())
    }

    pub fn set_scale(&mut self, handle: NodeHandle, scale: Vec3) -> Result<(), CoreError> {
        let idx = self.validate(handle)?;
        if self.local_scales[idx] != scale {
            self.local_scales[idx] = scale;
            self.mark_subtree_dirty(idx as u32);
        }
        Ok(())
    }

    pub fn local_position(&self, handle: NodeHandle) -> Result<Vec3, CoreError> {
        let idx = self.validate(handle)?;
        Ok(self.local_positions[idx])
    }

    /// Returns the live parent of a node, or `None` for the root.
    pub fn parent(&self, handle: NodeHandle) -> Result<Option<NodeHandle>, CoreError> {
        let idx = self.validate(handle)?;
        Ok(self.parents[idx].map(|p| NodeHandle::new(p, self.generations[p as usize])))
    }

    pub fn world_matrix(&self, handle: NodeHandle) -> Result<Mat4, CoreError> {
        let idx = self.validate(handle)?;
        Ok(self.world_matrices[idx])
    }

    pub fn name(&self, handle: NodeHandle) -> Result<&str, CoreError> {
        let idx = self.validate(handle)?;
        Ok(&self.names[idx])
    }

    pub fn active_node_count(&self) -> usize {
        self.alive.len() - self.free_list.len()
    }

    /// Formats a compact human-readable tree summary of active nodes for Scene Inspectors.
    pub fn format_tree_summary(&self, max_lines: usize) -> String {
        let mut lines = Vec::new();
        let limit = max_lines.max(1);
        self.append_tree_lines_iterative(limit, &mut lines);
        let total = self.active_node_count();
        if total > lines.len() {
            lines.push(format!("... (+{} more nodes)", total - lines.len()));
        }
        lines.join("\n")
    }

    fn append_tree_lines_iterative(&self, limit: usize, out: &mut Vec<String>) {
        if self.alive.is_empty() || !self.alive[0] {
            return;
        }
        let mut stack: Vec<(usize, usize)> = vec![(0, 0)];
        while let Some((idx, depth)) = stack.pop() {
            if out.len() >= limit {
                break;
            }
            let prefix = if depth == 0 {
                String::new()
            } else {
                format!("{}|- ", "  ".repeat(depth - 1))
            };
            out.push(format!("{}{} (#{})", prefix, self.names[idx], idx));
            for &child_idx in self.children[idx].iter().rev() {
                stack.push((child_idx as usize, depth + 1));
            }
        }
    }

    fn mark_subtree_dirty(&mut self, root_idx: u32) {
        if self.dirty[root_idx as usize] {
            return;
        }
        // The newly queued suffix doubles as a breadth-first traversal.
        // Every dirty slot already has all its descendants queued.
        let mut cursor = self.dirty_queue.len();
        self.dirty[root_idx as usize] = true;
        self.dirty_queue.push(root_idx);
        while cursor < self.dirty_queue.len() {
            let parent = self.dirty_queue[cursor] as usize;
            cursor += 1;
            for &child in &self.children[parent] {
                if !self.dirty[child as usize] {
                    self.dirty[child as usize] = true;
                    self.dirty_queue.push(child);
                }
            }
        }
    }

    pub(crate) fn pending_updates(&self) -> &[u32] {
        &self.dirty_queue
    }

    pub(crate) fn world_revision(&self) -> u64 {
        self.world_revision
    }

    pub(crate) fn slot_count(&self) -> usize {
        self.alive.len()
    }

    /// Resolve only queued nodes. Each live dirty node is evaluated once,
    /// including when a child was edited before its parent.
    pub fn update_world_transforms(&mut self) -> usize {
        let mut updated = 0;
        for i in 0..self.dirty_queue.len() {
            let idx = self.dirty_queue[i] as usize;
            if !self.alive[idx] {
                self.dirty[idx] = false;
            } else if self.dirty[idx] {
                updated += self.resolve_node_world(idx);
            }
        }
        self.dirty_queue.clear();
        if updated != 0 {
            self.world_revision = self.world_revision.wrapping_add(1);
        }
        updated
    }

    fn resolve_node_world(&mut self, idx: usize) -> usize {
        // Reuse the iterative ancestor stack even for a reverse-ordered deep chain.
        let mut cursor = Some(idx);
        while let Some(c) = cursor {
            if !self.dirty[c] {
                break;
            }
            self.ancestor_chain.push(c);
            cursor = self.parents[c].map(|p| p as usize);
        }

        let updated = self.ancestor_chain.len();
        while let Some(node_idx) = self.ancestor_chain.pop() {
            let parent_world = self.parents[node_idx]
                .map(|p| self.world_matrices[p as usize])
                .unwrap_or(Mat4::IDENTITY);
            let local = Mat4::from_scale_rotation_translation(
                self.local_scales[node_idx],
                self.local_rotations[node_idx],
                self.local_positions[node_idx],
            );
            self.world_matrices[node_idx] = parent_world * local;
            self.dirty[node_idx] = false;
        }
        updated
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn propagates_parent_child_transforms() {
        let mut storage = TransformStorage::new();
        let root = storage.root_handle();
        let parent = storage.create_child(root, "Parent").unwrap();
        let child = storage.create_child(parent, "Child").unwrap();

        storage
            .set_position(parent, Vec3::new(10.0, 0.0, 0.0))
            .unwrap();
        storage
            .set_position(child, Vec3::new(0.0, 5.0, 0.0))
            .unwrap();

        let updated = storage.update_world_transforms();
        assert_eq!(updated, 3);

        let child_world = storage.world_matrix(child).unwrap();
        let world_pos = child_world.transform_point3(Vec3::ZERO);
        assert!((world_pos - Vec3::new(10.0, 5.0, 0.0)).length() < 1e-5);

        // Subsequent update with no dirty nodes does zero work.
        assert_eq!(storage.update_world_transforms(), 0);
    }

    #[test]
    fn reparents_before_flush_and_coalesces_dirty_descendants() {
        let mut nodes = TransformStorage::new();
        let root = nodes.root_handle();
        let a = nodes.create_child(root, "A").unwrap();
        let b = nodes.create_child(root, "B").unwrap();
        let c = nodes.create_child(a, "C").unwrap();
        let d = nodes.create_child(c, "D").unwrap();
        nodes.update_world_transforms();

        nodes.set_position(d, Vec3::Z).unwrap();
        nodes.set_parent(c, b).unwrap();
        nodes.set_position(b, Vec3::X).unwrap();
        nodes.set_position(b, Vec3::Y).unwrap();
        assert_eq!(nodes.dirty_queue.len(), 3);
        assert_eq!(nodes.update_world_transforms(), 3);
        assert_eq!(
            nodes.world_matrix(d).unwrap().transform_point3(Vec3::ZERO),
            Vec3::Y + Vec3::Z
        );

        nodes.translate(a, Vec3::ONE).unwrap();
        assert_eq!(nodes.update_world_transforms(), 1);
        assert_eq!(nodes.destroy_subtree(a).unwrap(), vec![a]);
        assert_eq!(nodes.destroy_subtree(b).unwrap(), vec![b, c, d]);
        assert_eq!(nodes.active_node_count(), 1);
    }

    #[test]
    fn reused_queued_slots_do_not_leak_links_or_grow_the_worklist() {
        let mut nodes = TransformStorage::new();
        let root = nodes.root_handle();
        let p = nodes.create_child(root, "Parent").unwrap();
        nodes.update_world_transforms();
        for _ in 0..100 {
            let a = nodes.create_child(root, "A").unwrap();
            let b = nodes.create_child(a, "B").unwrap();
            nodes.destroy_subtree(a).unwrap();
            assert!(!nodes.is_valid(b));
        }
        let replacement = nodes.create_child(p, "New").unwrap();
        assert_eq!(nodes.dirty_queue.len(), 2);
        assert_eq!(nodes.update_world_transforms(), 1);
        nodes.set_position(p, Vec3::X).unwrap();
        assert_eq!(nodes.update_world_transforms(), 2);
        assert_eq!(nodes.destroy_subtree(p).unwrap(), vec![p, replacement]);
        assert!(nodes.children[0].is_empty());
    }

    #[test]
    fn transform_batch_validates_every_row_before_writing() {
        let mut nodes = TransformStorage::new();
        let root = nodes.root_handle();
        let a = nodes.create_child(root, "A").unwrap();
        let stale = nodes.create_child(a, "B").unwrap();
        nodes.destroy_node(stale).unwrap();
        let b = nodes.create_child(a, "B").unwrap();
        nodes.update_world_transforms();
        let mut rows = [
            1., 2., 3., 0., 0., 2., 0., 2., 1., 1., 1., 0., 0., 0., 0., 0., 1., 1., 1., 1.,
        ];
        let handles = [a.to_u64(), b.to_u64()];
        assert!(nodes
            .set_transforms(&[a.to_u64(), stale.to_u64()], &rows)
            .is_err());
        assert!(nodes.set_transforms(&handles, &rows[..19]).is_err());
        for invalid in [f32::NAN, f32::INFINITY, f32::MAX, 0.] {
            rows[16] = invalid;
            assert!(nodes.set_transforms(&handles, &rows).is_err());
        }
        assert_eq!(nodes.local_position(a).unwrap(), Vec3::ZERO);
        assert_eq!(nodes.update_world_transforms(), 0);

        rows[16] = 1.;
        nodes.set_transforms(&handles, &rows).unwrap();
        assert_eq!(nodes.update_world_transforms(), 2);
        assert_eq!(
            nodes.world_matrix(b).unwrap().transform_point3(Vec3::ZERO),
            Vec3::new(-1., 2., 3.)
        );
        nodes
            .set_transforms(&[a.to_u64(), a.to_u64()], &rows)
            .unwrap();
        assert_eq!(nodes.local_position(a).unwrap(), Vec3::X);
        assert_eq!(nodes.update_world_transforms(), 2);
        nodes.set_transforms(&[], &[]).unwrap();
        assert_eq!(nodes.update_world_transforms(), 0);
    }

    #[test]
    fn invalidates_stale_handles_after_destroy() {
        let mut storage = TransformStorage::new();
        let root = storage.root_handle();
        let node_a = storage.create_child(root, "NodeA").unwrap();
        storage.destroy_node(node_a).unwrap();

        assert!(!storage.is_valid(node_a));
        assert!(storage.set_position(node_a, Vec3::ONE).is_err());

        // Slot reuse increments generation so old handle remains invalid.
        let node_b = storage.create_child(root, "NodeB").unwrap();
        assert_eq!(node_a.index(), node_b.index());
        assert_ne!(node_a.generation(), node_b.generation());
        assert!(storage.is_valid(node_b));
        assert!(!storage.is_valid(node_a));
    }

    #[test]
    fn rejects_cyclic_reparenting() {
        let mut storage = TransformStorage::new();
        let root = storage.root_handle();
        let a = storage.create_child(root, "A").unwrap();
        let b = storage.create_child(a, "B").unwrap();

        let err = storage.set_parent(a, b).unwrap_err();
        assert!(matches!(err, CoreError::CyclicHierarchy { .. }));
    }

    #[test]
    fn destroy_node_marks_entire_reparented_subtree_dirty() {
        let mut storage = TransformStorage::new();
        let root = storage.root_handle();
        let a = storage.create_child(root, "A").unwrap();
        let b = storage.create_child(a, "B").unwrap();
        let c = storage.create_child(b, "C").unwrap();

        storage.set_position(a, Vec3::new(10.0, 0.0, 0.0)).unwrap();
        storage.set_position(b, Vec3::new(0.0, 2.0, 0.0)).unwrap();
        storage.set_position(c, Vec3::new(0.0, 0.0, 3.0)).unwrap();
        storage.update_world_transforms();
        assert!(
            (storage
                .world_matrix(c)
                .unwrap()
                .transform_point3(Vec3::ZERO)
                - Vec3::new(10.0, 2.0, 3.0))
            .length()
                < 1e-5
        );

        // Destroying A reparents B under Root; grandchild C must also drop A's +10 X offset.
        storage.destroy_node(a).unwrap();
        storage.update_world_transforms();
        let c_pos = storage
            .world_matrix(c)
            .unwrap()
            .transform_point3(Vec3::ZERO);
        assert!((c_pos - Vec3::new(0.0, 2.0, 3.0)).length() < 1e-5);
    }

    #[test]
    fn resolves_and_formats_8192_deep_hierarchy_iteratively_without_stack_overflow() {
        let mut storage = TransformStorage::new();
        let mut parent = storage.root_handle();
        for i in 0..8_192 {
            let child = storage.create_child(parent, format!("N_{i}")).unwrap();
            storage
                .set_position(child, Vec3::new(1.0, 0.0, 0.0))
                .unwrap();
            parent = child;
        }
        let updated = storage.update_world_transforms();
        assert_eq!(updated, 8_193);
        let tip = storage
            .world_matrix(parent)
            .unwrap()
            .transform_point3(Vec3::ZERO);
        assert!((tip.x - 8_192.0).abs() < 1e-2);
        // Queue the deepest child first so the next flush must walk and
        // resolve a full chain of dirty ancestors in reverse.
        storage.translate(parent, Vec3::X).unwrap();
        storage.translate(storage.root_handle(), Vec3::Y).unwrap();
        assert_eq!(storage.update_world_transforms(), 8_193);
        let tip = storage
            .world_matrix(parent)
            .unwrap()
            .transform_point3(Vec3::ZERO);
        assert_eq!(tip, Vec3::new(8_193.0, 1.0, 0.0));
        let summary = storage.format_tree_summary(16);
        assert!(summary.contains("RootSceneNode"));
        assert!(summary.contains("more nodes"));
    }

    #[test]
    fn destroy_subtree_removes_descendants_iteratively_without_touching_siblings() {
        let mut storage = TransformStorage::new();
        let root = storage.root_handle();
        let branch_a = storage.create_child(root, "BranchA").unwrap();
        let child_a1 = storage.create_child(branch_a, "ChildA1").unwrap();
        let grand_a2 = storage.create_child(child_a1, "GrandA2").unwrap();
        let sibling_b = storage.create_child(root, "SiblingB").unwrap();

        let removed = storage.destroy_subtree(branch_a).unwrap();
        assert_eq!(removed.len(), 3);
        assert!(!storage.is_valid(branch_a));
        assert!(!storage.is_valid(child_a1));
        assert!(!storage.is_valid(grand_a2));
        assert!(storage.is_valid(sibling_b));
        assert_eq!(storage.active_node_count(), 2); // Root + SiblingB
    }
}
