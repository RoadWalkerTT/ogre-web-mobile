//! Transform large single-pose shadow casters once per frame. Per-batch output
//! ranges are disjoint even when the input vertex buffer is shared across skins.
use crate::pipeline::{StreamInstance, StreamVertex};
use crate::{BackendKind, InstancedBatch, SkinUniform, PBR_WGSL_SOURCE};
use std::collections::HashMap;
use std::mem::size_of;
use std::num::NonZeroU64;

const MIN_VERTICES: u64 = 32768;
const MAX_VERTICES: u64 = 1 << 20;
const MAX_JOBS: usize = 32;
const POSITION_SIZE: u64 = 16;
const POSE_WORDS: u64 = 3;
pub const POSE_STRIDE: u64 = POSE_WORDS * POSITION_SIZE;

// RenderQueue sorts by material, mesh, skin, cast_shadows. Only the model
// differs for a matching non-casting copy immediately before its caster.
// Morph weights are per mesh, and the skin slot names a single palette.
fn has_copy(batches: &[InstancedBatch], index: usize) -> bool {
    let Some(copy) = index.checked_sub(1).and_then(|i| batches.get(i)) else {
        return false;
    };
    let caster = &batches[index];
    !copy.cast_shadows
        && copy.instance_count == 1
        && copy.mesh_id == caster.mesh_id
        && copy.skin_index == caster.skin_index
        && copy.material_id == caster.material_id
}

// A ground-plane reflection is exact in world space. Any other transform
// retains the general local-pose path, including translated mirrors.
fn mirror_y(a: &StreamInstance, b: &StreamInstance) -> bool {
    let cols = |i: &StreamInstance| {
        let m = i.transform;
        [m.model_col0, m.model_col1, m.model_col2, m.model_col3]
    };
    cols(a)
        .into_iter()
        .zip(cols(b))
        .all(|([x, y, z, w], v)| [x, -y, z, w] == v)
}

const STRIDE: u64 = 256;
const _: () = assert!(size_of::<StreamVertex>() == 120 && size_of::<StreamInstance>() == 112);

pub(crate) fn eligible(vertices: &[StreamVertex]) -> bool {
    (MIN_VERTICES..=MAX_VERTICES).contains(&(vertices.len() as u64))
}

pub(crate) fn supported(device: &wgpu::Device) -> bool {
    let limits = device.limits();
    limits.max_compute_workgroup_size_x >= 64
        && limits.max_compute_invocations_per_workgroup >= 64
        && limits.max_compute_workgroups_per_dimension >= MAX_VERTICES as u32 / 64
        && limits.max_storage_buffers_per_shader_stage >= 2
        && limits.max_storage_buffer_binding_size >= (MAX_VERTICES * POSITION_SIZE) as u32
        && limits.max_dynamic_uniform_buffers_per_pipeline_layout >= 2
        && limits.min_uniform_buffer_offset_alignment <= STRIDE as u32
}

#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
struct Params {
    instance: StreamInstance,
    start: u32,
    count: u32,
    pose_start: u32,
    layout_kind: u32,
}

struct Job {
    attributes: Option<u32>,
    shared: bool,
    id: u32,
    skin: u32,
    count: u32,
}

pub(crate) fn palette_usage(backend: BackendKind) -> wgpu::BufferUsages {
    if matches!(backend, BackendKind::WebGpu | BackendKind::Metal)
        || (cfg!(target_os = "android")
            && backend == BackendKind::Vulkan
            && option_env!("OGRE_ANDROID_VULKAN_ANIMATION") == Some("1"))
    {
        wgpu::BufferUsages::STORAGE
    } else {
        wgpu::BufferUsages::empty()
    }
}

const JOB_BYTES: u64 = STRIDE * MAX_JOBS as u64;

// In the tiled variant consecutive workgroups cover a small span of the
// source mesh across every actor, keeping the 120-byte vertex reads local.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CrowdLayout {
    Rows,
    Tiled64,
    Tiled32,
    Shared64,
}

impl CrowdLayout {
    fn select(backend: BackendKind, limits: &wgpu::Limits) -> Self {
        match backend {
            BackendKind::WebGpu => Self::Shared64,
            BackendKind::Metal
                if cfg!(feature = "metal-crowd-32")
                    && limits.max_compute_workgroups_per_dimension >= MAX_VERTICES as u32 / 32 =>
            {
                Self::Tiled32
            }
            BackendKind::Metal => Self::Tiled64,
            _ => Self::Rows,
        }
    }
}

struct Crowd {
    layout: CrowdLayout,
    pipeline: wgpu::ComputePipeline,
    // One bind group for the current source. Output and palette resizing
    // already invalidate all pose bindings.
    binding: Option<(wgpu::Buffer, wgpu::BindGroup)>,
}

impl Crowd {
    fn supported(limits: &wgpu::Limits) -> bool {
        limits.max_storage_buffers_per_shader_stage >= 3
            && u64::from(limits.max_uniform_buffer_binding_size) >= JOB_BYTES
            && limits.max_compute_workgroups_per_dimension >= MAX_JOBS as u32
            && limits.max_bindings_per_bind_group >= 13
    }

    fn new(device: &wgpu::Device, layout: CrowdLayout) -> Self {
        // Share the PBR morph, normal and joint math with regular vertex
        // skinning. Index the palette and job uniforms directly. Passing
        // ShadowWork by value introduced one-code-value rounding differences
        // in Android pose captures, even in the single-actor fallback.
        let skinning = PBR_WGSL_SOURCE.replace("u_skin.joints[", "actor_skins[actor_skin].joints[");
        let skinning = if layout == CrowdLayout::Shared64 {
            skinning.replacen(
                "const SKIP_EMPTY_NORMAL: bool = false;",
                "const SKIP_EMPTY_NORMAL: bool = true;",
                1,
            )
        } else {
            skinning
        };
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("OgreWM crowd animation"),
            source: wgpu::ShaderSource::Wgsl(
                format!(
                    "{}\n{}",
                    skinning,
                    include_str!("shaders/pre_skin.wgsl")
                        .replace("work.", "actor_jobs[actor_row].task.")
                )
                .into(),
            ),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("OgreWM crowd animation"),
            layout: None,
            module: &module,
            entry_point: Some(match layout {
                CrowdLayout::Shared64 => "prepare_shared_crowd",
                CrowdLayout::Tiled32 => "prepare_tiled_crowd_32",
                CrowdLayout::Tiled64 => "prepare_tiled_crowd",
                CrowdLayout::Rows => "prepare_crowd",
            }),
            compilation_options: Default::default(),
            cache: None,
        });
        Self {
            layout,
            pipeline,
            binding: None,
        }
    }

    fn dispatch(&self, pass: &mut wgpu::ComputePass<'_>, vertices: u32, actors: u32) {
        match self.layout {
            CrowdLayout::Shared64 => pass.dispatch_workgroups(1, vertices.div_ceil(64), 1),
            CrowdLayout::Tiled32 => pass.dispatch_workgroups(actors, vertices.div_ceil(32), 1),
            CrowdLayout::Tiled64 => pass.dispatch_workgroups(actors, vertices.div_ceil(64), 1),
            CrowdLayout::Rows => pass.dispatch_workgroups(vertices.div_ceil(64), actors, 1),
        }
    }

    fn bind(
        &mut self,
        device: &wgpu::Device,
        source: &wgpu::Buffer,
        output: &wgpu::Buffer,
        jobs: &wgpu::Buffer,
        skins: &wgpu::Buffer,
    ) -> &wgpu::BindGroup {
        if self
            .binding
            .as_ref()
            .is_none_or(|(buffer, _)| buffer != source)
        {
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("OgreWM crowd animation"),
                layout: &self.pipeline.get_bind_group_layout(0),
                entries: &[(8, source), (9, output), (11, jobs), (12, skins)].map(
                    |(binding, buffer)| wgpu::BindGroupEntry {
                        binding,
                        resource: buffer.as_entire_binding(),
                    },
                ),
            });
            self.binding = Some((source.clone(), group));
        }
        &self.binding.as_ref().unwrap().1
    }
}

// Only the active slice is uploaded, but array indexing in WGSL can use
// a fixed stride and a single uniform binding on all supported adapters.
fn stage_job(row: &mut [u8], values: &Params, skin: u32) -> bool {
    let (params, tail) = row.split_at_mut(size_of::<Params>());
    let slot = &mut tail[..size_of::<u32>()];
    let bytes = bytemuck::bytes_of(values);
    let index = bytemuck::bytes_of(&skin);
    if params == bytes && slot == index {
        return false;
    }
    params.copy_from_slice(bytes);
    slot.copy_from_slice(index);
    true
}

// Store the live length alongside the first palette. Comparing this word
// separately makes a shrinking list dirty even when its prefix is unchanged.
fn stage_length(rows: &mut [u8], count: u32) -> bool {
    let offset = size_of::<Params>() + size_of::<u32>();
    let active = &mut rows[offset..offset + size_of::<u32>()];
    let bytes = count.to_ne_bytes();
    if active == bytes {
        return false;
    }
    active.copy_from_slice(&bytes);
    true
}

// One position stream already exists for all actors. The depth-only pass
// needs only a word per visible actor per tile to reuse the same index draw.
const DEPTH_ROWS: usize = MAX_JOBS * crate::uniforms::SHADOW_ATLAS_TILES;
type DepthRows = [u32; DEPTH_ROWS];

struct InstancedDepth {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    group: Option<wgpu::BindGroup>,
    bases: wgpu::Buffer,
    uploaded: Option<DepthRows>,
}

impl InstancedDepth {
    fn new(
        device: &wgpu::Device,
        frame: &wgpu::BindGroupLayout,
        shadow: &wgpu::RenderPipelineDescriptor<'_>,
    ) -> Self {
        let label = Some("OgreWM instanced shadow poses");
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label,
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                count: None,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: NonZeroU64::new(POSITION_SIZE),
                },
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label,
            bind_group_layouts: &[frame, &layout],
            push_constant_ranges: &[],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label,
            source: wgpu::ShaderSource::Wgsl(format!("{}\n{}",crate::renderer::SHADOW_WGSL_SOURCE, r#"
@group(1) @binding(0) var<storage,read> world_positions: array<vec4<f32>>;
@vertex
fn vs_shadow_instances(@location(0) base: u32, @builtin(vertex_index) vertex: u32) -> @builtin(position) vec4<f32> {
    return u_cascade.light_view_proj * world_positions[base + vertex];
}
"#).into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label,
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_shadow_instances"),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: 4,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![0 => Uint32],
                }],
                compilation_options: Default::default(),
            },
            primitive: shadow.primitive,
            depth_stencil: shadow.depth_stencil.clone(),
            multisample: shadow.multisample,
            fragment: None,
            multiview: None,
            cache: None,
        });
        let bases = device.create_buffer(&wgpu::BufferDescriptor {
            label,
            size: size_of::<DepthRows>() as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            pipeline,
            layout,
            group: None,
            bases,
            uploaded: None,
        }
    }

    fn bind(&mut self, device: &wgpu::Device, positions: &wgpu::Buffer) {
        self.group = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("OgreWM shadow positions"),
            layout: &self.layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: positions.as_entire_binding(),
            }],
        }));
    }
}

pub(crate) struct DepthInstances<'a> {
    gpu: &'a InstancedDepth,
    group: &'a wgpu::BindGroup,
    rows: DepthRows,
    end: usize,
    first: usize,
    runs: [Option<(&'a wgpu::Buffer, u32, u32)>; MAX_JOBS],
    count: usize,
}

impl<'a> DepthInstances<'a> {
    pub fn push(&mut self, buffer: &'a wgpu::Buffer, index_count: u32, base: u32) {
        // Membership is determined by the existing cascade/spot checks.
        // Adjacent compatible index ranges share one instanced depth draw.
        self.rows[self.end] = base;
        self.end += 1;
        if self.count != 0 {
            let (indices, count, instances) = self.runs[self.count - 1].as_mut().unwrap();
            if *indices == buffer && *count == index_count {
                *instances += 1;
                return;
            }
        }
        self.runs[self.count] = Some((buffer, index_count, 1));
        self.count += 1;
    }

    pub fn has_draws(&self) -> bool {
        self.count != 0
    }

    pub fn draw_tile(
        &mut self,
        pass: &mut wgpu::RenderPass<'_>,
        frame: &wgpu::BindGroup,
        offset: u32,
    ) -> u32 {
        pass.set_pipeline(&self.gpu.pipeline);
        pass.set_bind_group(0, frame, &[offset, 0]);
        pass.set_bind_group(1, self.group, &[]);
        pass.set_vertex_buffer(0, self.gpu.bases.slice(..));
        let mut start = self.first as u32;
        for &(indices, count, n) in self.runs[..self.count].iter().flatten() {
            pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..count, 0, start..start + n);
            start += n;
        }
        let saved = self.end - self.first - self.count;
        self.count = 0;
        self.first = self.end;
        saved as u32
    }

    pub fn finish(self) -> DepthRows {
        self.rows
    }
}

pub(crate) struct ShadowCache {
    depth: Option<InstancedDepth>,
    pub pipeline: wgpu::RenderPipeline,
    compute: wgpu::ComputePipeline,
    compute_shared: wgpu::ComputePipeline,
    crowd: Option<Crowd>,
    #[cfg(target_os = "android")]
    dispatches: u32,
    pub reuse: bool,
    pose_offsets: Vec<Option<u64>>,
    actor_offsets: Vec<Option<[u32; 4]>>,
    layout: wgpu::BindGroupLayout,
    groups: HashMap<u32, wgpu::BindGroup>,
    positions: Option<wgpu::Buffer>,
    params: wgpu::Buffer,
    bytes: Vec<u8>,
    jobs: Vec<Job>,
    offsets: Vec<Option<u64>>,
    input_limit: u64,
}

impl ShadowCache {
    pub(crate) fn accepts_mesh(&self, mesh: &crate::pipeline::GpuMesh) -> bool {
        let src = &mesh.vertex_buffer;
        src.usage().contains(wgpu::BufferUsages::STORAGE)
            && src.size() <= self.input_limit
            && u64::from(mesh.index_count) >= src.size() / size_of::<StreamVertex>() as u64
    }

    pub fn new(
        device: &wgpu::Device,
        backend: BackendKind,
        desc: &wgpu::RenderPipelineDescriptor<'_>,
        frame: &wgpu::BindGroupLayout,
        vertex_storage: bool,
    ) -> Self {
        let pipeline = device.create_render_pipeline(desc);
        let depth = (!palette_usage(backend).is_empty()
            && vertex_storage
            && device.limits().max_bind_groups >= 2)
            .then(|| InstancedDepth::new(device, frame, desc));
        let entry = |binding, ty, size| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty,
                has_dynamic_offset: ty == wgpu::BufferBindingType::Uniform,
                min_binding_size: NonZeroU64::new(size),
            },
            count: None,
        };
        use wgpu::BufferBindingType::{Storage, Uniform};
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("OgreWM shadow pose bindings"),
            entries: &[
                entry(4, Uniform, size_of::<SkinUniform>() as u64),
                entry(8, Storage { read_only: true }, 8),
                entry(9, Storage { read_only: false }, POSITION_SIZE),
                entry(10, Uniform, size_of::<Params>() as u64),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("OgreWM shared shadow poses"),
            source: wgpu::ShaderSource::Wgsl(
                format!(
                    "{}\n{}",
                    PBR_WGSL_SOURCE,
                    include_str!("shaders/pre_skin.wgsl")
                )
                .into(),
            ),
        });
        let compute = |entry| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("OgreWM shared shadow poses"),
                layout: Some(&pipeline_layout),
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("OgreWM shadow pose params"),
            size: JOB_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            pipeline,
            depth,
            compute: compute("prepare_shadows"),
            compute_shared: compute("prepare_shared"),
            crowd: (!palette_usage(backend).is_empty() && Crowd::supported(&device.limits()))
                .then(|| Crowd::new(device, CrowdLayout::select(backend, &device.limits()))),
            #[cfg(target_os = "android")]
            dispatches: 0,
            reuse: true,
            pose_offsets: Vec::new(),
            actor_offsets: Vec::new(),
            layout,
            groups: HashMap::new(),
            positions: None,
            params,
            bytes: vec![0; STRIDE as usize * MAX_JOBS],
            jobs: Vec::with_capacity(MAX_JOBS),
            offsets: Vec::new(),
            input_limit: device.limits().max_storage_buffer_binding_size as u64,
        }
    }

    pub fn depth_instances(&self) -> Option<DepthInstances<'_>> {
        let gpu = self.depth.as_ref().filter(|_| self.jobs.len() >= 2)?;
        Some(DepthInstances {
            gpu,
            group: gpu.group.as_ref()?,
            rows: [0; DEPTH_ROWS],
            end: 0,
            first: 0,
            runs: [None; MAX_JOBS],
            count: 0,
        })
    }

    // The queue writes the entire small table before submitting the encoder.
    // Stable tile membership needs no uploads after the first frame.
    pub fn upload_depth_rows(&mut self, queue: &wgpu::Queue, rows: DepthRows) {
        if let Some(depth) = &mut self.depth {
            if depth.uploaded.as_ref() != Some(&rows) {
                queue.write_buffer(&depth.bases, 0, bytemuck::cast_slice(&rows));
                depth.uploaded = Some(rows);
            }
        }
    }

    pub fn invalidate(&mut self) {
        self.groups.clear();
        if let Some(crowd) = &mut self.crowd {
            crowd.binding = None;
        }
    }

    #[cfg(target_os = "android")]
    pub fn dispatch_count(&self) -> u32 {
        self.dispatches
    }

    pub fn output(&self) -> Option<&wgpu::Buffer> {
        self.positions.as_ref()
    }
    pub fn actor(&self, batch: usize) -> Option<[u32; 4]> {
        self.actor_offsets[batch]
    }

    // All prepared positions have the same float4 stride. Select the range
    // with base_vertex so adjacent casters can share the vertex/index bindings.
    pub fn prepared(&self, batch: usize) -> Option<(&wgpu::Buffer, i32)> {
        let base = i32::try_from(self.offsets[batch]? / POSITION_SIZE).ok()?;
        Some((self.positions.as_ref()?, base))
    }

    pub fn pose(&self, batch: usize) -> Option<wgpu::BufferSlice<'_>> {
        let offset = self.pose_offsets[batch]?;
        Some(self.positions.as_ref()?.slice(offset..))
    }

    // Up to two million posed vertices across all jobs on larger devices.
    // Keep the existing single-job cap and respect each storage binding limit.
    // Other batches use the ordinary vertex program at full geometry detail.
    #[allow(clippy::too_many_arguments)]
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        belt: Option<&mut wgpu::util::StagingBelt>,
        encoder: &mut wgpu::CommandEncoder,
        batches: &[InstancedBatch],
        meshes: &HashMap<u32, crate::pipeline::ResidentMesh>,
        instances: &[StreamInstance],
        skin: &wgpu::Buffer,
        skin_stride: u64,
        timing: Option<&mut crate::gpu_timer::Recording<'_>>,
    ) {
        self.jobs.clear();
        #[cfg(target_os = "android")]
        {
            self.dispatches = 0;
        }
        let mut params_changed = false;
        self.offsets.clear();
        self.offsets.resize(batches.len(), None);
        self.actor_offsets.clear();
        self.actor_offsets.resize(batches.len(), None);
        self.pose_offsets.clear();
        self.pose_offsets.resize(batches.len(), None);
        let mut count = 0u64;
        let mut words = 0u64;
        // Guarantee space for remaining shadow vertices even with a small
        // storage binding limit. Workgroup and vertex caps are unchanged.
        let limit_words = self.input_limit / POSITION_SIZE;
        let budget = (2 * MAX_VERTICES).min(limit_words);
        let extra_words = limit_words.saturating_sub(budget);
        for (index, batch) in batches.iter().enumerate() {
            if !batch.cast_shadows || batch.instance_count != 1 || batch.skin_index == 0 {
                continue;
            }
            let id = batch.mesh_id.0;
            let Some(mesh) = meshes.get(&id) else {
                continue;
            };
            let src = &mesh.vertex_buffer;
            let n = src.size() / size_of::<StreamVertex>() as u64;
            if !self.accepts_mesh(mesh)
                || count + n > budget
                || u64::from(batch.skin_index) >= skin.size() / skin_stride
            {
                continue;
            }
            let Some(&instance) = instances.get(batch.first_instance as usize) else {
                continue;
            };
            let mirrored = has_copy(batches, index);
            let repeated = || {
                batches.iter().any(|b| {
                    b.skin_index != batch.skin_index
                        && b.skin_index != 0
                        && meshes
                            .get(&b.mesh_id.0)
                            .is_some_and(|m| m.index_buffer == mesh.index_buffer)
                })
            };
            // World positions already exist for the shadow pass. Store one
            // additional normal/UV.x per vertex. All copies of the *same*
            // vertex buffer share UV.y and RGB within this frame.
            let pose_start = words + n;
            let available = extra_words - (words - count);
            // A single actor and its reflection also form an instanced pair.
            // Keep both in the animated pass to preserve opaque draw order
            // when switching between a crowd and a close-up.
            let world = self.reuse
                && if mirrored {
                    instances
                        .get(batches[index - 1].first_instance as usize)
                        .is_some_and(|copy| mirror_y(&instance, copy))
                } else {
                    repeated()
                };
            let existing = world
                .then(|| {
                    self.jobs
                        .iter()
                        .find_map(|j| j.attributes.filter(|_| meshes[&j.id].vertex_buffer == *src))
                })
                .flatten();
            let compact_words = if existing.is_some() { n } else { 2 * n };
            let (layout_kind, attributes, extra) = if world && compact_words <= available {
                let attr = existing.unwrap_or((pose_start + n) as u32);
                let mut offsets = [words as u32, pose_start as u32, attr, 0];
                self.actor_offsets[index] = Some(offsets);
                if mirrored {
                    offsets[3] = 1;
                    self.actor_offsets[index - 1] = Some(offsets);
                }
                (
                    if existing.is_some() { 1 } else { 2 },
                    Some(attr),
                    compact_words,
                )
            } else if self.reuse && mirrored && n * POSE_WORDS <= available {
                let offset = Some(pose_start * POSITION_SIZE);
                self.pose_offsets[index - 1] = offset;
                self.pose_offsets[index] = offset;
                (0, None, n * POSE_WORDS)
            } else {
                (0, None, 0)
            };
            let values = Params {
                instance,
                start: words as u32,
                count: n as u32,
                pose_start: pose_start as u32,
                layout_kind,
            };
            let off = self.jobs.len() * STRIDE as usize;
            params_changed |= stage_job(
                &mut self.bytes[off..off + STRIDE as usize],
                &values,
                batch.skin_index,
            );
            self.jobs.push(Job {
                attributes,
                shared: extra > 0,
                id,
                skin: batch.skin_index,
                count: n as u32,
            });
            self.offsets[index] = Some(words * POSITION_SIZE);
            words = pose_start + extra;
            count += n;
            if self.jobs.len() == MAX_JOBS {
                break;
            }
        }
        if count == 0 {
            return;
        }
        let size = (words.div_ceil(65536) * 65536 * POSITION_SIZE).min(self.input_limit);
        if self.positions.as_ref().map_or(0, wgpu::Buffer::size) < size {
            self.invalidate();
            if let Some(depth) = &mut self.depth {
                depth.group = None;
            }
            self.positions = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("OgreWM shadow positions"),
                size,
                mapped_at_creation: false,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::STORAGE,
            }));
        }
        let output = self.positions.as_ref().unwrap();
        if let Some(depth) = self.depth.as_mut().filter(|d| d.group.is_none()) {
            depth.bind(device, output);
        }
        if self
            .crowd
            .as_ref()
            .is_some_and(|crowd| crowd.layout == CrowdLayout::Shared64)
        {
            params_changed |= stage_length(&mut self.bytes, self.jobs.len() as u32);
        }
        // Params keep their offsets when the job list shrinks. The compute
        // pass still runs every frame because joint data may have changed.
        if params_changed {
            let bytes = &self.bytes[..self.jobs.len() * STRIDE as usize];
            if let Some(belt) = belt {
                belt.write_buffer(
                    encoder,
                    &self.params,
                    0,
                    NonZeroU64::new(bytes.len() as u64).unwrap(),
                    device,
                )
                .copy_from_slice(bytes);
            } else {
                queue.write_buffer(&self.params, 0, bytes);
            }
        }
        let stamps = timing.map(|t| t.pre_skin(encoder));
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("OgreWM shared shadow poses"),
            timestamp_writes: stamps,
        });
        if let Some(crowd) = &mut self.crowd {
            let first = &self.jobs[0];
            let source = &meshes[&first.id].vertex_buffer;
            // Mesh aliases share a GPU vertex buffer, but can have different
            // skin slots, model transforms, morph weights and output offsets.
            // Distinct sources and shadow-only jobs keep the single-pose path.
            if self.jobs.len() > 1
                && skin_stride == size_of::<SkinUniform>() as u64
                && skin.size() <= self.input_limit
                && skin.usage().contains(wgpu::BufferUsages::STORAGE)
                && self.jobs.iter().all(|job| {
                    job.shared
                        && job.count == first.count
                        && meshes[&job.id].vertex_buffer == *source
                })
            {
                pass.set_pipeline(&crowd.pipeline);
                pass.set_bind_group(
                    0,
                    crowd.bind(device, source, output, &self.params, skin),
                    &[],
                );
                crowd.dispatch(&mut pass, first.count, self.jobs.len() as u32);
                #[cfg(target_os = "android")]
                {
                    self.dispatches = 1;
                }
                return;
            }
        }
        #[cfg(target_os = "android")]
        {
            self.dispatches = self.jobs.len() as u32;
        }
        for (i, job) in self.jobs.iter().enumerate() {
            let group = self.groups.entry(job.id).or_insert_with(|| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: None,
                    layout: &self.layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 4,
                            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                                buffer: skin,
                                offset: 0,
                                size: NonZeroU64::new(size_of::<SkinUniform>() as u64),
                            }),
                        },
                        wgpu::BindGroupEntry {
                            binding: 8,
                            resource: meshes[&job.id].vertex_buffer.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 9,
                            resource: output.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 10,
                            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                                buffer: &self.params,
                                offset: 0,
                                size: NonZeroU64::new(size_of::<Params>() as u64),
                            }),
                        },
                    ],
                })
            });
            if i == 0 || self.jobs[i - 1].shared != job.shared {
                pass.set_pipeline(if job.shared {
                    &self.compute_shared
                } else {
                    &self.compute
                });
            }
            pass.set_bind_group(
                0,
                &*group,
                &[job.skin * skin_stride as u32, i as u32 * STRIDE as u32],
            );
            pass.dispatch_workgroups(job.count.div_ceil(64), 1, 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::offset_of;

    #[test]
    fn only_exact_ground_reflections_can_reuse_world_coordinates() {
        use ogre_core::{Mat4, Vec3};
        let stream = |model: Mat4| StreamInstance {
            transform: crate::InstanceData::from_cols_array_2d(model.to_cols_array_2d()),
            blend: [0.; 12],
        };
        let model = Mat4::from_translation(Vec3::new(4., 0.9, -6.))
            * Mat4::from_rotation_z(0.3)
            * Mat4::from_scale(Vec3::new(1., 2., 3.));
        let mirror = Mat4::from_scale(Vec3::new(1., -1., 1.)) * model;
        assert!(mirror_y(&stream(model), &stream(mirror)));
        assert!(!mirror_y(&stream(model), &stream(model)));
        assert!(!mirror_y(
            &stream(model),
            &stream(Mat4::from_translation(Vec3::Y) * mirror)
        ));
        assert!(!mirror_y(
            &stream(model),
            &stream(Mat4::from_scale(Vec3::new(-1., 1., 1.)) * model)
        ));
    }

    #[test]
    fn copy_must_match_mesh_material_and_skin() {
        use ogre_core::{MaterialId, MeshId};
        let caster = InstancedBatch {
            mesh_id: MeshId(1),
            material_id: MaterialId(2),
            skin_index: 3,
            cast_shadows: true,
            first_instance: 1,
            instance_count: 1,
        };
        let copy = InstancedBatch {
            cast_shadows: false,
            first_instance: 0,
            ..caster
        };
        assert!(!has_copy(&[caster], 0));
        assert!(has_copy(&[copy, caster], 1));
        for mismatch in [
            InstancedBatch {
                mesh_id: MeshId(2),
                ..copy
            },
            InstancedBatch {
                material_id: MaterialId(1),
                ..copy
            },
            InstancedBatch {
                skin_index: 4,
                ..copy
            },
            InstancedBatch {
                instance_count: 2,
                ..copy
            },
            caster,
        ] {
            assert!(!has_copy(&[mismatch, caster], 1));
        }
    }

    #[test]
    fn gpu_preparation_preserves_skin_morph_color_uv_and_shadow() {
        use crate::{InstanceData, RenderConfig, WgpuContext};
        use ogre_core::{Mat4, Vec3};
        use wgpu::{util::DeviceExt, BufferUsages as Usage};

        let Ok(ctx) = pollster::block_on(WgpuContext::initialize(&RenderConfig::default(), None))
        else {
            assert!(std::env::var_os("OGRE_REQUIRE_GPU_TESTS").is_none());
            return;
        };
        let device = &ctx.device;
        if !supported(device) {
            return;
        }
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl(
                format!(
                    "{}\n{}",
                    PBR_WGSL_SOURCE,
                    include_str!("shaders/pre_skin.wgsl")
                )
                .into(),
            ),
        });
        let init = |data: &[u8], usage| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents: data,
                usage,
            })
        };
        let mut v = StreamVertex::from(ogre_assets::Vertex::new(
            [1., 2., 3.],
            [0., 1., 0.],
            [0.25, 0.75],
        ));
        v.vertex.weights[0] = 1.;
        v.color = [0.5, 0.25, 1.];
        v.displacements[0] = [2f32.to_bits(), 0, 0, 1 << 24];
        // The second record starts eight bytes past a 16-byte boundary.
        // Exercise both remaining delta channels at that alignment.
        let mut other = v;
        other.displacements[1] = [0, 4f32.to_bits(), 0, 6 << 24];
        other.displacements[2] = [0, 0, 6f32.to_bits(), 12 << 24];
        other.vertex.uv = [0.5, 0.125];
        let input = init(bytemuck::cast_slice(&[v, other]), Usage::STORAGE);
        let skin = SkinUniform::from_matrices(&[Mat4::from_translation(Vec3::Y)]);
        let palette = init(bytemuck::bytes_of(&skin), Usage::UNIFORM);
        let model = Mat4::from_translation(Vec3::Z * 4.);
        let work = Params {
            instance: StreamInstance {
                transform: InstanceData::from_cols_array_2d(model.to_cols_array_2d()),
                blend: [0.5; 12],
            },
            start: 0,
            count: 2,
            pose_start: 2,
            layout_kind: 0,
        };
        // Shadow only, local pose, compact world pose with and without
        // the additional UV and colour write.
        for (shared, layout_kind) in [(false, 0), (true, 0), (true, 1), (true, 2)] {
            let params = init(
                bytemuck::bytes_of(&Params {
                    layout_kind,
                    ..work
                }),
                Usage::UNIFORM,
            );
            let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: None,
                layout: None,
                module: &shader,
                entry_point: Some(if shared {
                    "prepare_shared"
                } else {
                    "prepare_shadows"
                }),
                compilation_options: Default::default(),
                cache: None,
            });
            let output = init(&[0; 128], Usage::STORAGE | Usage::COPY_SRC);
            let read = device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: 128,
                usage: Usage::COPY_DST | Usage::MAP_READ,
                mapped_at_creation: false,
            });
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[(4, &palette), (8, &input), (9, &output), (10, &params)].map(
                    |(binding, b)| wgpu::BindGroupEntry {
                        binding,
                        resource: b.as_entire_binding(),
                    },
                ),
            });
            let mut encoder = device.create_command_encoder(&Default::default());
            {
                let mut pass = encoder.begin_compute_pass(&Default::default());
                pass.set_pipeline(&pipeline);
                pass.set_bind_group(0, &group, &[]);
                pass.dispatch_workgroups(1, 1, 1);
            }
            encoder.copy_buffer_to_buffer(&output, 0, &read, 0, read.size());
            ctx.queue.submit([encoder.finish()]);
            read.slice(..)
                .map_async(wgpu::MapMode::Read, |result| result.unwrap());
            let _ = device.poll(wgpu::Maintain::Wait);
            let bytes = read.slice(..).get_mapped_range();
            let values: &[f32] = bytemuck::cast_slice(&bytes);
            assert_eq!(&values[..8], &[2., 3., 7., 1., 2., 5., 10., 1.]);
            if layout_kind != 0 {
                assert_eq!(values[8], 0.);
                assert!((values[9] - 1.).abs() < 1e-5);
                assert_eq!(&values[10..12], &[0., 0.25]);
                assert_eq!(values[15], 0.5);
                if layout_kind == 2 {
                    assert_eq!(&values[16..20], &[0.75, 0.5, 0.25, 1.]);
                    assert_eq!(&values[20..24], &[0.125, 0.5, 0.25, 1.]);
                } else {
                    assert_eq!(&values[16..24], &[0.; 8]);
                }
                assert_eq!(&values[24..], &[0.; 8]);
            } else if shared {
                assert_eq!(&values[8..12], &[2., 3., 3., 1.]);
                assert!((values[13] - 1.).abs() < 1e-5);
                assert_eq!(&values[15..20], &[0.25, 0.75, 0.5, 0.25, 1.]);
                assert_eq!(&values[20..24], &[2., 5., 6., 1.]);
                assert_eq!(&values[27..], &[0.5, 0.125, 0.5, 0.25, 1.]);
            } else {
                assert_eq!(&values[8..], &[0.; 24]);
            }
        }
    }

    #[test]
    fn grouped_depth_keeps_tile_membership_and_distinct_instance_bases() {
        use crate::{RenderConfig, WgpuContext};
        use wgpu::{util::DeviceExt, BufferUsages as Usage};

        let Ok(ctx) = pollster::block_on(WgpuContext::initialize(&RenderConfig::default(), None))
        else {
            assert!(std::env::var_os("OGRE_REQUIRE_GPU_TESTS").is_none());
            return;
        };
        if !ctx
            .adapter
            .get_downlevel_capabilities()
            .flags
            .contains(wgpu::DownlevelFlags::VERTEX_STORAGE)
        {
            return;
        }
        let device = &ctx.device;
        let init = |contents: &[u8], usage| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents,
                usage,
            })
        };
        let frame = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: [0, 1]
                .map(|binding| wgpu::BindGroupLayoutEntry {
                    binding,
                    visibility: wgpu::ShaderStages::VERTEX,
                    count: None,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: NonZeroU64::new(64),
                    },
                })
                .as_slice(),
        });
        let matrix = init(
            bytemuck::cast_slice(&glam::Mat4::IDENTITY.to_cols_array()),
            Usage::UNIFORM,
        );
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &frame,
            entries: &[0, 1].map(|binding| wgpu::BindGroupEntry {
                binding,
                resource: matrix.as_entire_binding(),
            }),
        });
        let format = wgpu::TextureFormat::Depth32Float;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl(crate::renderer::SHADOW_WGSL_SOURCE.into()),
        });
        let mut depth = InstancedDepth::new(
            device,
            &frame,
            &wgpu::RenderPipelineDescriptor {
                label: None,
                layout: None,
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_prepared"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                primitive: Default::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format,
                    depth_write_enabled: true,
                    depth_compare: wgpu::CompareFunction::Less,
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                fragment: None,
                multiview: None,
                cache: None,
            },
        );
        let positions: Vec<_> = [0.75f32, 0.25]
            .into_iter()
            .flat_map(|z| [[-1., -1., z, 1.], [1., -1., z, 1.], [0., 1., z, 1.]])
            .collect();
        let mesh = crate::pipeline::GpuMesh {
            index_buffer: init(bytemuck::cast_slice(&[0u32, 1, 2]), Usage::INDEX),
            index_count: 3,
            vertex_buffer: init(bytemuck::cast_slice(&positions), Usage::STORAGE),
        };
        depth.bind(device, &mesh.vertex_buffer);
        let size = wgpu::Extent3d {
            width: 2,
            height: 1,
            depth_or_array_layers: 1,
        };
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let read = init(&[0; 8], Usage::MAP_READ | Usage::COPY_DST);
        let mut encoder = device.create_command_encoder(&Default::default());
        let view = tex.create_view(&Default::default());
        let mut draws = DepthInstances {
            gpu: &depth,
            group: depth.group.as_ref().unwrap(),
            rows: [0; DEPTH_ROWS],
            end: 0,
            first: 0,
            runs: [None; MAX_JOBS],
            count: 0,
        };
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_viewport(0., 0., 1., 1., 0., 1.);
            draws.push(&mesh.index_buffer, mesh.index_count, 3);
            draws.push(&mesh.index_buffer, mesh.index_count, 0);
            assert_eq!(draws.draw_tile(&mut pass, &group, 0), 1);
            assert!(!draws.has_draws());
            pass.set_viewport(1., 0., 1., 1., 0., 1.);
            draws.push(&mesh.index_buffer, mesh.index_count, 0);
            assert_eq!(draws.draw_tile(&mut pass, &group, 0), 0);
        }
        ctx.queue
            .write_buffer(&depth.bases, 0, bytemuck::cast_slice(&draws.finish()));
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::DepthOnly,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &read,
                layout: Default::default(),
            },
            size,
        );
        ctx.queue.submit([encoder.finish()]);
        read.slice(..)
            .map_async(wgpu::MapMode::Read, |r| r.unwrap());
        device.poll(wgpu::Maintain::Wait);
        assert_eq!(
            bytemuck::cast_slice::<_, f32>(&read.slice(..).get_mapped_range()),
            &[0.25, 0.75]
        );
    }

    #[test]
    fn crowd_checks_limits_and_tracks_palette_changes() {
        let mut limits = wgpu::Limits::default();
        assert!(Crowd::supported(&limits));
        limits.max_storage_buffers_per_shader_stage = 2;
        assert!(!Crowd::supported(&limits));
        limits.max_storage_buffers_per_shader_stage = 3;
        limits.max_uniform_buffer_binding_size = JOB_BYTES as u32 - 1;
        assert!(!Crowd::supported(&limits));

        let mut row = [0u8; STRIDE as usize];
        let values: Params = bytemuck::Zeroable::zeroed();
        assert!(stage_job(&mut row, &values, 3));
        assert!(!stage_job(&mut row, &values, 3));
        assert!(stage_job(&mut row, &values, 7));
        assert_eq!(&row[128..132], &7u32.to_ne_bytes());
        assert!(row[132..].iter().all(|&b| b == 0));
        assert!(stage_length(&mut row, 14));
        assert!(!stage_length(&mut row, 14));
        assert!(!stage_job(&mut row, &values, 7));
        assert!(stage_length(&mut row, 13));
        assert_eq!(&row[132..136], &13u32.to_ne_bytes());
    }

    #[test]
    fn crowd_preserves_independent_palettes_models_and_morphs() {
        check_crowd::<14>(CrowdLayout::Rows);
    }

    #[test]
    fn tiled_crowd_preserves_partial_groups_and_distinct_animation() {
        assert_eq!(
            palette_usage(BackendKind::WebGpu),
            wgpu::BufferUsages::STORAGE
        );
        assert!(palette_usage(BackendKind::WebGl2).is_empty());
        assert_eq!(
            palette_usage(BackendKind::Metal),
            wgpu::BufferUsages::STORAGE
        );
        let mut limits = wgpu::Limits::default();
        assert_eq!(
            CrowdLayout::select(BackendKind::WebGpu, &limits),
            CrowdLayout::Shared64
        );
        assert_eq!(
            CrowdLayout::select(BackendKind::Metal, &limits),
            if cfg!(feature = "metal-crowd-32") {
                CrowdLayout::Tiled32
            } else {
                CrowdLayout::Tiled64
            }
        );
        limits.max_compute_workgroups_per_dimension = MAX_VERTICES as u32 / 32 - 1;
        assert_eq!(
            CrowdLayout::select(BackendKind::Metal, &limits),
            CrowdLayout::Tiled64
        );
        assert_eq!(
            CrowdLayout::select(BackendKind::WebGpu, &limits),
            CrowdLayout::Shared64
        );
        check_crowd::<14>(CrowdLayout::Tiled64);
        check_crowd::<14>(CrowdLayout::Tiled32);
        check_crowd::<2>(CrowdLayout::Shared64);
        check_crowd::<13>(CrowdLayout::Shared64);
        check_crowd::<14>(CrowdLayout::Shared64);
        check_crowd::<32>(CrowdLayout::Shared64);
    }

    fn check_crowd<const ACTORS: u32>(layout: CrowdLayout) {
        use crate::{InstanceData, RenderConfig, WgpuContext};
        use ogre_core::{Mat4, Vec3};
        use wgpu::{util::DeviceExt, BufferUsages as Usage};

        let Ok(ctx) = pollster::block_on(WgpuContext::initialize(&RenderConfig::default(), None))
        else {
            assert!(std::env::var_os("OGRE_REQUIRE_GPU_TESTS").is_none());
            return;
        };
        let device = &ctx.device;
        if !supported(device) || !Crowd::supported(&device.limits()) {
            assert!(std::env::var_os("OGRE_REQUIRE_GPU_TESTS").is_none());
            return;
        }
        let init = |contents: &[u8], usage| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents,
                usage,
            })
        };
        const VERTICES: u32 = 8 * 64 + 1; // last workgroup has a single live lane
        let mut vertex = StreamVertex::from(ogre_assets::Vertex::new(
            [1., 2., 3.],
            [0., 1., 0.],
            [0.25, 0.75],
        ));
        vertex.vertex.joints = [0, 1, 0, 0];
        vertex.vertex.weights = [0.25, 0.75, 0., 0.];
        vertex.color = [0.5, 0.25, 1.];
        vertex.displacements[0] = [2f32.to_bits(), 0, 0, 1 << 24];
        let vertices = init(
            bytemuck::cast_slice(&[vertex; VERTICES as usize]),
            Usage::STORAGE,
        );
        let palettes: Vec<_> = (0..=ACTORS)
            .map(|slot| {
                SkinUniform::from_matrices(&[
                    Mat4::from_translation(Vec3::Y * slot as f32),
                    Mat4::from_translation(Vec3::Y * (slot as f32 + 4.)),
                ])
            })
            .collect();
        let skin = init(bytemuck::cast_slice(&palettes), Usage::STORAGE);
        let mut rows = vec![0u8; JOB_BYTES as usize];
        for actor in 0..ACTORS {
            let model = Mat4::from_translation(Vec3::Z * actor as f32);
            let start = actor * VERTICES * 2;
            let job = Params {
                instance: StreamInstance {
                    transform: InstanceData::from_cols_array_2d(model.to_cols_array_2d()),
                    blend: [actor as f32 / 16.; 12],
                },
                start,
                count: VERTICES,
                pose_start: start + VERTICES,
                layout_kind: if actor == ACTORS - 1 { 2 } else { 1 },
            };
            let offset = actor as usize * STRIDE as usize;
            stage_job(
                &mut rows[offset..offset + STRIDE as usize],
                &job,
                ACTORS - actor,
            );
        }
        if layout == CrowdLayout::Shared64 {
            stage_length(&mut rows, ACTORS);
            if (ACTORS as usize) < MAX_JOBS {
                // A stale adjacent job must never run and overwrite actor 0.
                let start = ACTORS as usize * STRIDE as usize;
                rows.copy_within(0..STRIDE as usize, start);
                rows[start + 128..start + 132].copy_from_slice(&0u32.to_ne_bytes());
            }
        }
        let params = init(&rows, Usage::UNIFORM);
        let size = u64::from((ACTORS * 2 + 1) * VERTICES) * POSITION_SIZE;
        let output = init(&vec![0; size as usize], Usage::STORAGE | Usage::COPY_SRC);
        let read = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size,
            usage: Usage::MAP_READ | Usage::COPY_DST,
            mapped_at_creation: false,
        });
        let mut crowd = Crowd::new(device, layout);
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&crowd.pipeline);
            pass.set_bind_group(
                0,
                crowd.bind(device, &vertices, &output, &params, &skin),
                &[],
            );
            crowd.dispatch(&mut pass, VERTICES, ACTORS);
        }
        encoder.copy_buffer_to_buffer(&output, 0, &read, 0, size);
        ctx.queue.submit([encoder.finish()]);
        read.slice(..)
            .map_async(wgpu::MapMode::Read, |r| r.unwrap());
        device.poll(wgpu::Maintain::Wait);
        let bytes = read.slice(..).get_mapped_range();
        let values: &[[f32; 4]] = bytemuck::cast_slice(&bytes);
        for actor in 0..ACTORS {
            let start = actor * VERTICES * 2;
            let expected = [
                1. + actor as f32 / 8.,
                5. + (ACTORS - actor) as f32,
                3. + actor as f32,
                1.,
            ];
            for i in 0..VERTICES {
                assert_eq!(values[(start + i) as usize], expected);
                let normal = values[(start + VERTICES + i) as usize];
                assert!((normal[1] - 1.).abs() < 1e-5);
                assert_eq!(normal[3], 0.25);
                assert_eq!(
                    values[(ACTORS * VERTICES * 2 + i) as usize],
                    [0.75, 0.5, 0.25, 1.]
                );
            }
        }
    }

    #[test]
    fn shader_offsets_match_stream_and_padded_job_layout() {
        // The compute shader reads pairs of tightly packed 32-bit words.
        assert_eq!(offset_of!(StreamVertex, vertex), 0);
        assert_eq!(offset_of!(ogre_assets::Vertex, position), 0);
        assert_eq!(offset_of!(ogre_assets::Vertex, normal), 3 * 4);
        assert_eq!(offset_of!(ogre_assets::Vertex, uv), 6 * 4);
        assert_eq!(offset_of!(StreamVertex, color), 14 * 4);
        assert_eq!(offset_of!(ogre_assets::Vertex, joints), 8 * 4);
        assert_eq!(offset_of!(ogre_assets::Vertex, weights), 10 * 4);
        assert_eq!(offset_of!(StreamVertex, displacements), 18 * 4);
        assert_eq!(size_of::<StreamVertex>(), 30 * 4);
        assert_eq!(offset_of!(StreamInstance, blend), 64);
        assert_eq!(offset_of!(Params, start), 112);
        assert_eq!(offset_of!(Params, count), 116);
        assert_eq!(offset_of!(Params, pose_start), 120);
        assert_eq!(offset_of!(Params, layout_kind), 124);
        assert_eq!(size_of::<Params>(), 128);
        assert_eq!(POSE_STRIDE, 48);
        assert_eq!(STRIDE % 256, 0);
    }
}
