use crate::error::CoreError;
use crate::handle::Handle;
use crate::math::{Mat4, Quat, Vec3};

#[derive(Debug)]
pub struct SceneNodeTag;

/// Opaque generational handle referencing a node in [`TransformStorage`].
pub type NodeHandle = Handle<SceneNodeTag>;

/// Structure-of-Arrays (SoA) transform storage inspired by Ogre-Next DOD architecture.
///
/// Index `0` is permanently reserved as the root scene node.
#[derive(Debug)]
pub struct TransformStorage {
    names: Vec<String>,
    generations: Vec<u32>,
    alive: Vec<bool>,
    parents: Vec<Option<u32>>,
    local_positions: Vec<Vec3>,
    local_rotations: Vec<Quat>,
    local_scales: Vec<Vec3>,
    world_matrices: Vec<Mat4>,
    dirty: Vec<bool>,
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
            local_positions: Vec::with_capacity(64),
            local_rotations: Vec::with_capacity(64),
            local_scales: Vec::with_capacity(64),
            world_matrices: Vec::with_capacity(64),
            dirty: Vec::with_capacity(64),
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
        self.parents.push(parent);
        self.local_positions.push(Vec3::ZERO);
        self.local_rotations.push(Quat::IDENTITY);
        self.local_scales.push(Vec3::ONE);
        self.world_matrices.push(Mat4::IDENTITY);
        self.dirty.push(true);
        NodeHandle::new(index, 0)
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
            self.parents[idx] = Some(parent_idx);
            self.local_positions[idx] = Vec3::ZERO;
            self.local_rotations[idx] = Quat::IDENTITY;
            self.local_scales[idx] = Vec3::ONE;
            self.world_matrices[idx] = Mat4::IDENTITY;
            self.dirty[idx] = true;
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

        // Re-parent direct children to root and mark their entire subtrees dirty.
        let target = idx as u32;
        let mut reparented = Vec::new();
        for (child_idx, parent) in self.parents.iter_mut().enumerate() {
            if self.alive[child_idx] && *parent == Some(target) {
                *parent = Some(0);
                reparented.push(child_idx as u32);
            }
        }
        for child_idx in reparented {
            self.mark_subtree_dirty(child_idx);
        }

        self.alive[idx] = false;
        self.parents[idx] = None;
        self.generations[idx] = self.generations[idx].wrapping_add(1);
        self.free_list.push(target);
        Ok(())
    }

    /// Destroys `handle` and every descendant node iteratively without reparenting to root.
    /// Returns all destroyed [`NodeHandle`]s so callers can detach/remove associated entities.
    pub fn destroy_subtree(&mut self, handle: NodeHandle) -> Result<Vec<NodeHandle>, CoreError> {
        let root_idx = self.validate(handle)?;
        if root_idx == 0 {
            return Err(CoreError::RootNodeImmutable);
        }

        let mut children: Vec<Vec<usize>> = vec![Vec::new(); self.alive.len()];
        for (idx, parent) in self.parents.iter().enumerate() {
            if self.alive[idx] {
                if let Some(p) = *parent {
                    let p_usize = p as usize;
                    if p_usize < children.len() {
                        children[p_usize].push(idx);
                    }
                }
            }
        }

        let mut stack = vec![root_idx];
        let mut destroyed = Vec::new();
        while let Some(curr) = stack.pop() {
            if !self.alive[curr] {
                continue;
            }
            let h = NodeHandle::new(curr as u32, self.generations[curr]);
            destroyed.push(h);
            for &child in &children[curr] {
                stack.push(child);
            }
            self.alive[curr] = false;
            self.parents[curr] = None;
            self.generations[curr] = self.generations[curr].wrapping_add(1);
            self.free_list.push(curr as u32);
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

        self.parents[child_idx] = Some(parent_idx as u32);
        self.mark_subtree_dirty(child_idx as u32);
        Ok(())
    }

    pub fn set_position(&mut self, handle: NodeHandle, position: Vec3) -> Result<(), CoreError> {
        let idx = self.validate(handle)?;
        self.local_positions[idx] = position;
        self.mark_subtree_dirty(idx as u32);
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
        self.local_rotations[idx] = rotation.normalize();
        self.mark_subtree_dirty(idx as u32);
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
        self.local_scales[idx] = scale;
        self.mark_subtree_dirty(idx as u32);
        Ok(())
    }

    pub fn local_position(&self, handle: NodeHandle) -> Result<Vec3, CoreError> {
        let idx = self.validate(handle)?;
        Ok(self.local_positions[idx])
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
        self.alive.iter().filter(|&&is_alive| is_alive).count()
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
        // Build O(N) children adjacency list so formatting deep/large hierarchies never overflows
        // the call stack and runs in linear time.
        let mut children: Vec<Vec<usize>> = vec![Vec::new(); self.alive.len()];
        for (idx, parent) in self.parents.iter().enumerate() {
            if self.alive[idx] {
                if let Some(p) = *parent {
                    let p_usize = p as usize;
                    if p_usize < children.len() {
                        children[p_usize].push(idx);
                    }
                }
            }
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
            for &child_idx in children[idx].iter().rev() {
                stack.push((child_idx, depth + 1));
            }
        }
    }

    fn mark_subtree_dirty(&mut self, root_idx: u32) {
        let mut stack = vec![root_idx];
        while let Some(curr) = stack.pop() {
            let curr_usize = curr as usize;
            if self.dirty[curr_usize] {
                continue;
            }
            self.dirty[curr_usize] = true;
            for (idx, parent) in self.parents.iter().enumerate() {
                if self.alive[idx] && *parent == Some(curr) {
                    stack.push(idx as u32);
                }
            }
        }
    }

    /// Batch updates all dirty nodes in SoA memory and returns the number of updated nodes.
    pub fn update_world_transforms(&mut self) -> usize {
        let len = self.alive.len();
        let mut updated = 0usize;

        for idx in 0..len {
            if self.alive[idx] && self.dirty[idx] {
                updated += self.resolve_node_world(idx);
            }
        }

        updated
    }

    fn resolve_node_world(&mut self, idx: usize) -> usize {
        if !self.dirty[idx] {
            return 0;
        }

        // Collect dirty ancestor chain iteratively and evaluate top-down so arbitrarily deep
        // hierarchies (e.g. 8,192+ chained nodes in WASM) never overflow the call stack.
        let mut chain = Vec::new();
        let mut cursor = Some(idx);
        while let Some(c) = cursor {
            if !self.dirty[c] {
                break;
            }
            chain.push(c);
            cursor = self.parents[c].map(|p| p as usize);
        }

        let updated = chain.len();
        for node_idx in chain.into_iter().rev() {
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
