use crate::backend::{BackendKind, RenderConfig};
use crate::error::RenderError;
use bytemuck::{Pod, Zeroable};
use ogre_core::{MaterialId, MeshId, RenderableInstance, SceneManager};

/// Built-in WGSL Metallic-Roughness PBR shader source (GGX + IBL + Multi-Light + Shadow PCF).
pub const PBR_WGSL_SOURCE: &str = include_str!("shaders/pbr.wgsl");

/// Built-in WGSL directional shadow map depth shader.
pub const SHADOW_WGSL_SOURCE: &str = include_str!("shaders/shadow.wgsl");

/// Built-in WGSL Compositor post-process shader (Kawase Bloom + FXAA + ACES Tone Mapping).
pub const POSTPROCESS_WGSL_SOURCE: &str = include_str!("shaders/postprocess.wgsl");

/// Built-in WGSL HDRI Skybox background shader (reuses Split-Sum IBL prefiltered env texture).
pub const SKYBOX_WGSL_SOURCE: &str = include_str!("shaders/skybox.wgsl");

/// Built-in WGSL multi-stage Dual Kawase Bloom pyramid shader.
pub const BLOOM_WGSL_SOURCE: &str = include_str!("shaders/bloom.wgsl");

/// Built-in WGSL world-space debug line draw shader (AABBs and light gizmos).
pub const DEBUG_WGSL_SOURCE: &str = include_str!("shaders/debug.wgsl");

/// Per-instance GPU vertex buffer element (`VertexStepMode::Instance`).
#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
pub struct InstanceData {
    pub model_col0: [f32; 4],
    pub model_col1: [f32; 4],
    pub model_col2: [f32; 4],
    pub model_col3: [f32; 4],
}

impl InstanceData {
    pub fn from_cols_array_2d(m: [[f32; 4]; 4]) -> Self {
        Self {
            model_col0: m[0],
            model_col1: m[1],
            model_col2: m[2],
            model_col3: m[3],
        }
    }
}

/// Sorted draw command produced by the DOD extract phase.
#[derive(Debug, Clone, Copy)]
pub struct DrawCommand {
    pub mesh_id: MeshId,
    pub material_id: MaterialId,
    pub world_matrix: [[f32; 4]; 4],
    pub skin_index: u32,
    pub cast_shadows: bool,
}

/// Contiguous instanced draw batch sharing `(mesh_id, material_id, skin_index, cast_shadows)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InstancedBatch {
    pub mesh_id: MeshId,
    pub material_id: MaterialId,
    pub skin_index: u32,
    pub cast_shadows: bool,
    pub first_instance: u32,
    pub instance_count: u32,
}

/// Render telemetry returned after each frame submission.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FrameRenderStats {
    pub draw_calls: u32,
    pub instance_count: u32,
    pub culled_entities: u32,
    pub debug_line_count: u32,
}

/// Frame-local DOD render queue supporting material sorting and GPU instancing batching.
#[derive(Debug, Default)]
pub struct RenderQueue {
    commands: Vec<DrawCommand>,
    instances: Vec<InstanceData>,
    batches: Vec<InstancedBatch>,
}

impl RenderQueue {
    pub fn new() -> Self {
        Self {
            commands: Vec::with_capacity(256),
            instances: Vec::with_capacity(256),
            batches: Vec::with_capacity(64),
        }
    }

    /// Extracts all visible renderables without mutating scene culling stats.
    pub fn extract_from_scene(&mut self, scene: &SceneManager) {
        let raw = scene.collect_renderables();
        self.build_from_renderables(raw);
    }

    /// Extracts frustum-culled visible renderables from `scene` and builds instanced batches.
    pub fn extract_visible_from_scene(&mut self, scene: &mut SceneManager) {
        let raw = scene.collect_visible_renderables();
        self.build_from_renderables(raw);
    }

    /// Appends extra instanced matrices (such as DOD particle billboards) as a single GPU batch.
    pub fn push_extra_instances(
        &mut self,
        mesh_id: MeshId,
        material_id: MaterialId,
        matrices: &[ogre_core::Mat4],
    ) {
        if matrices.is_empty() {
            return;
        }
        let first = self.instances.len() as u32;
        for mat in matrices {
            let cols = mat.to_cols_array_2d();
            self.instances.push(InstanceData::from_cols_array_2d(cols));
        }
        self.batches.push(InstancedBatch {
            mesh_id,
            material_id,
            skin_index: 0,
            cast_shadows: false,
            first_instance: first,
            instance_count: matrices.len() as u32,
        });
    }

    pub fn build_from_renderables(&mut self, mut raw: Vec<RenderableInstance>) {
        self.build::<true>(&mut raw);
    }

    /// Sort the caller's reusable list in place and populate only the buffers
    /// consumed by `render_instanced`. Leaves `commands()` empty.
    pub fn build_batches(&mut self, raw: &mut [RenderableInstance]) {
        self.build::<false>(raw);
    }

    fn build<const KEEP_COMMANDS: bool>(&mut self, raw: &mut [RenderableInstance]) {
        self.commands.clear();
        self.instances.clear();
        self.batches.clear();
        self.instances.reserve(raw.len());
        if KEEP_COMMANDS {
            self.commands.reserve(raw.len());
        }

        // Sort by (material_id, mesh_id, skin_index, cast_shadows) for coherent GPU instancing.
        raw.sort_unstable_by_key(|item| {
            (
                item.material_id.0,
                item.mesh_id.0,
                item.skin_index,
                item.cast_shadows,
            )
        });

        for item in raw {
            let cols = item.world_matrix.to_cols_array_2d();
            if KEEP_COMMANDS {
                self.commands.push(DrawCommand {
                    mesh_id: item.mesh_id,
                    material_id: item.material_id,
                    world_matrix: cols,
                    skin_index: item.skin_index,
                    cast_shadows: item.cast_shadows,
                });
            }
            self.instances.push(InstanceData::from_cols_array_2d(cols));

            if let Some(last) = self.batches.last_mut() {
                if last.mesh_id == item.mesh_id
                    && last.material_id == item.material_id
                    && last.skin_index == item.skin_index
                    && last.cast_shadows == item.cast_shadows
                {
                    last.instance_count += 1;
                    continue;
                }
            }
            let first = (self.instances.len() - 1) as u32;
            self.batches.push(InstancedBatch {
                mesh_id: item.mesh_id,
                material_id: item.material_id,
                skin_index: item.skin_index,
                cast_shadows: item.cast_shadows,
                first_instance: first,
                instance_count: 1,
            });
        }
    }

    /// Replace one transform in the existing sorted instance stream. The row
    /// is a batch offset, not an entity ID. Mesh and material keys are unchanged.
    pub fn update_instance_world(&mut self, row: usize, world: ogre_core::Mat4) {
        let cols = world.to_cols_array_2d();
        self.instances[row] = InstanceData::from_cols_array_2d(cols);
        if let Some(command) = self.commands.get_mut(row) {
            command.world_matrix = cols;
        }
    }

    pub fn commands(&self) -> &[DrawCommand] {
        &self.commands
    }

    pub fn instances(&self) -> &[InstanceData] {
        &self.instances
    }

    pub fn batches(&self) -> &[InstancedBatch] {
        &self.batches
    }
}

/// Active wgpu device and queue wrapper shared by Web and Mobile targets.
pub struct WgpuContext {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub backend: BackendKind,
}

impl WgpuContext {
    /// Initializes a headless or surface-compatible `wgpu` context using the requested backend policy.
    pub async fn initialize(
        config: &RenderConfig,
        compatible_surface: Option<&wgpu::Surface<'_>>,
    ) -> Result<Self, RenderError> {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: config.preference.to_wgpu_backends(),
            ..Default::default()
        });

        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface,
                force_fallback_adapter: false,
            })
            .await
            .ok_or(RenderError::AdapterNotFound)?;

        let backend = BackendKind::from(adapter.get_info().backend);
        let limits = config.preference.required_limits(backend);

        let (device, queue) = adapter
            .request_device(
                &wgpu::DeviceDescriptor {
                    label: Some("OgreWM Device"),
                    required_features: wgpu::Features::empty(),
                    required_limits: limits,
                    memory_hints: wgpu::MemoryHints::Performance,
                },
                None,
            )
            .await
            .map_err(|err| RenderError::DeviceRequestFailed(err.to_string()))?;

        Ok(Self {
            instance,
            adapter,
            device,
            queue,
            backend,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ogre_core::Vec3;

    #[test]
    fn batch_only_preserves_sort_keys_transforms_and_draw_ranges() {
        let mut raw: Vec<_> = (0..513)
            .map(|i| RenderableInstance {
                entity: ogre_core::EntityHandle::new(i, 0),
                mesh_id: MeshId(i % 3),
                material_id: MaterialId((i / 3) % 2),
                skin_index: (i / 6) % 4,
                cast_shadows: (i / 24) % 2 == 0,
                world_matrix: ogre_core::Mat4::from_translation(Vec3::new(i as f32, 7.0, -3.0)),
            })
            .collect();
        let mut full = RenderQueue::new();
        full.build_from_renderables(raw.clone());
        let mut streamed = RenderQueue::default();
        streamed.build_batches(&mut raw);

        assert_eq!(full.commands().len(), raw.len());
        assert_eq!(streamed.commands.capacity(), 0);
        assert_eq!(streamed.batches().len(), 48);
        assert_eq!(streamed.batches(), full.batches());
        assert_eq!(
            bytemuck::cast_slice::<_, u8>(streamed.instances()),
            bytemuck::cast_slice::<_, u8>(full.instances()),
        );
        for (actual, expected) in raw.iter().zip(full.commands()) {
            assert_eq!(
                actual.world_matrix.to_cols_array_2d(),
                expected.world_matrix
            );
        }

        // A shorter frame reuses the same storage and cannot draw stale instances.
        let data = streamed.instances.as_ptr();
        let batches = streamed.batches.as_ptr();
        streamed.build_batches(&mut raw[..2]);
        assert_eq!(streamed.instances.as_ptr(), data);
        assert_eq!(streamed.batches.as_ptr(), batches);
        assert_eq!(streamed.instances().len(), 2);
        assert_eq!(streamed.batches().len(), 1);
        assert_eq!(streamed.batches()[0].instance_count, 2);

        full.build_batches(&mut []);
        assert!(full.commands().is_empty());
        assert!(full.instances().is_empty());
        assert!(full.batches().is_empty());
    }

    #[test]
    fn sorts_and_batches_identical_mesh_material_instances() {
        let mut sm = SceneManager::new("BatchTest");
        let root = sm.root_scene_node();

        for i in 0..5 {
            let n = sm.create_scene_node(root, format!("Cube_{i}")).unwrap();
            sm.nodes_mut()
                .set_position(n, Vec3::new(i as f32, 0.0, 0.0))
                .unwrap();
            let mat = if i % 2 == 0 {
                MaterialId(1)
            } else {
                MaterialId(2)
            };
            let e = sm.create_entity(format!("E_{i}"), MeshId(0), mat);
            sm.attach_entity_to_node(e, n).unwrap();
        }
        sm.update_scene_graph();

        let mut queue = RenderQueue::new();
        queue.extract_from_scene(&sm);

        assert_eq!(queue.instances().len(), 5);
        assert_eq!(queue.batches().len(), 2);
        assert_eq!(queue.batches()[0].material_id, MaterialId(1));
        assert_eq!(queue.batches()[0].instance_count, 3);
        assert_eq!(queue.batches()[1].material_id, MaterialId(2));
        assert_eq!(queue.batches()[1].instance_count, 2);
    }
}
