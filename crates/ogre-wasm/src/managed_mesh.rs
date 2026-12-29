//! Explicit ownership for XML assets. Keep legacy count-based loaders and
//! glTF transactions independent of individually releasable mesh slots.
use super::*;

impl WasmOgreEngine {
    fn can_release_mesh(&self, id: u32) -> bool {
        self.managed_meshes.contains(&id) && !self.scene.live_resource_references().0.contains(&id)
    }

    fn retire_mesh(&mut self, id: u32) {
        if let Some(renderer) = &mut self.renderer {
            // Dropping our reference is safe while wgpu retains pending work.
            renderer.unload_mesh(id);
        }
    }
}

#[wasm_bindgen]
impl WasmOgreEngine {
    /// Import all submeshes, returning the actual (possibly sparse) slot IDs.
    pub fn load_managed_mesh_xml(&mut self, xml: &str) -> Result<Vec<u32>, JsValue> {
        let meshes = parse_ogre_mesh_xml(xml).map_err(|err| JsValue::from_str(&err.to_string()))?;
        let bytes = meshes
            .iter()
            .map(mesh_accounted_bytes)
            .fold(0usize, usize::saturating_add);
        self.check_and_add_resident_bytes(bytes, "managed mesh")?;
        Ok(meshes
            .into_iter()
            .map(|mesh| {
                let id = self.alloc_mesh_slot(mesh);
                self.managed_meshes.insert(id);
                id
            })
            .collect())
    }

    /// Preserve every live reference, including LODs and invisible entities.
    pub fn release_managed_mesh(&mut self, id: u32) -> bool {
        if !self.can_release_mesh(id) {
            return false;
        }
        self.retire_mesh(id);
        self.managed_meshes.remove(&id);
        let slot = id as usize;
        let old = &mut self.meshes[slot];
        self.resident_asset_bytes -= mesh_accounted_bytes(old);
        *old = MeshData {
            name: String::new(),
            vertices: vec![],
            indices: vec![],
            morph_targets: vec![],
            tangents: vec![],
        };
        self.mesh_alive[slot] = false;
        self.pop_trailing_tombstones();
        true
    }

    /// Validate ownership, submesh count and net memory usage before mutating anything.
    pub fn replace_managed_mesh_xml(&mut self, id: u32, xml: &str) -> Result<(), JsValue> {
        if !self.can_release_mesh(id) {
            return Err(JsValue::from_str("mesh missing or still referenced"));
        }
        let mut meshes =
            parse_ogre_mesh_xml(xml).map_err(|err| JsValue::from_str(&err.to_string()))?;
        if meshes.len() != 1 {
            return Err(JsValue::from_str("expected one replacement submesh"));
        }
        let mesh = meshes.pop().unwrap();
        let old = mesh_accounted_bytes(&self.meshes[id as usize]);
        let new = mesh_accounted_bytes(&mesh);
        if old < new {
            self.check_and_add_resident_bytes(new - old, "mesh replacement")?;
        } else {
            self.resident_asset_bytes -= old - new;
        }
        self.retire_mesh(id);
        self.meshes[id as usize] = mesh;
        Ok(())
    }

    /// Bytes in the renderer's logical mesh allocations, excluding driver overhead.
    pub fn gpu_mesh_bytes(&self) -> f64 {
        self.renderer
            .as_ref()
            .map_or(0, PbrRenderer::gpu_mesh_bytes) as f64
    }
}
