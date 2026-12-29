//! Batch full-resolution, independently skinned and morphed characters.
//! Geometry equality alone is insufficient. Preserve all atlas bindings,
//! alpha mode, culling and common lighting parameters. Vary paint per actor.
use super::*;

const CAPACITY: usize = 64; // at most 32 prepared poses and their reflections
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Actor {
    offsets: [u32; 4],
    paint: MaterialUniform,
}
const _: () = assert!(size_of::<Actor>() == 304 && std::mem::offset_of!(Actor, offsets) == 0);

// The coverage filter encodes the actor in the index stream. In builds
// without it the vertex stage can fetch offsets directly per instance.
fn instance_offsets() -> bool {
    !cfg!(target_os = "android")
}
const OFFSET_LAYOUT: [wgpu::VertexBufferLayout<'static>; 1] = [wgpu::VertexBufferLayout {
    array_stride: size_of::<Actor>() as u64,
    step_mode: wgpu::VertexStepMode::Instance,
    attributes: &wgpu::vertex_attr_array![0 => Uint32x4],
}];

struct Group {
    lead: usize,
    start: u32,
    count: u32,
}
pub(super) struct Animated {
    pipelines: [lighting::Variant; 2],
    layout: wgpu::BindGroupLayout,
    rows: wgpu::Buffer,
    binding: Option<(wgpu::Buffer, wgpu::BindGroup)>,
    groups: Vec<Group>,
    skip: Vec<bool>,
    pending: Vec<usize>,
    data: Vec<Actor>,
    uploaded: Vec<Actor>,
    #[cfg(all(target_os = "ios", target_abi = "sim"))]
    pub(super) needs_metal_setup: bool,
    #[cfg(target_os = "android")]
    filter: Option<coverage::Coverage>,
}
impl Animated {
    pub(super) fn new(
        device: &wgpu::Device,
        frame: &wgpu::BindGroupLayout,
        material: &wgpu::BindGroupLayout,
        format: wgpu::TextureFormat,
        sample_count: u32,
        backend: BackendKind,
    ) -> Self {
        let entry = |binding, visibility, size| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            count: None,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: NonZeroU64::new(size),
            },
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Character pose and appearance"),
            entries: &[
                entry(0, wgpu::ShaderStages::VERTEX, 16),
                entry(
                    1,
                    if instance_offsets() {
                        wgpu::ShaderStages::FRAGMENT
                    } else {
                        wgpu::ShaderStages::VERTEX_FRAGMENT
                    },
                    size_of::<Actor>() as u64,
                ),
            ],
        });
        let rows = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Animated instances"),
            size: (CAPACITY * size_of::<Actor>()) as u64,
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_DST
                | if instance_offsets() {
                    wgpu::BufferUsages::VERTEX
                } else if vulkan::coverage_enabled() {
                    wgpu::BufferUsages::UNIFORM
                } else {
                    wgpu::BufferUsages::empty()
                },
            mapped_at_creation: false,
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[frame, material, &layout],
            push_constant_ranges: &[],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Animated instances"),
            source: wgpu::ShaderSource::Wgsl(
                format!(
                    "{}\n{}",
                    lighting::shader(backend),
                    include_str!("../shaders/animated.wgsl")
                )
                .into(),
            ),
        });
        let pipeline = |cull_mode| {
            let module = module.clone();
            let pipeline_layout = pipeline_layout.clone();
            lighting::Variant::new(device, backend, move |device, options, variant| {
                let module = variant.unwrap_or(&module);
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("Animated instances"),
                    layout: Some(&pipeline_layout),
                    vertex: wgpu::VertexState {
                        module,
                        entry_point: Some(if instance_offsets() {
                            "vs_animated_instances"
                        } else {
                            "vs_animated"
                        }),
                        buffers: if instance_offsets() {
                            &OFFSET_LAYOUT
                        } else {
                            &[]
                        },
                        compilation_options: Default::default(),
                    },
                    fragment: Some(wgpu::FragmentState {
                        module,
                        entry_point: Some("fs_animated"),
                        targets: &[Some(wgpu::ColorTargetState {
                            format,
                            blend: Some(wgpu::BlendState::REPLACE),
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                        compilation_options: options,
                    }),
                    primitive: wgpu::PrimitiveState {
                        cull_mode,
                        ..Default::default()
                    },
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: DEPTH_FORMAT,
                        depth_write_enabled: true,
                        depth_compare: wgpu::CompareFunction::Less,
                        stencil: Default::default(),
                        bias: Default::default(),
                    }),
                    multisample: wgpu::MultisampleState {
                        count: sample_count,
                        ..Default::default()
                    },
                    multiview: None,
                    cache: None,
                })
            })
        };
        Self {
            pipelines: [pipeline(Some(wgpu::Face::Back)), pipeline(None)],
            layout,
            rows,
            binding: None,
            groups: vec![],
            skip: vec![],
            pending: vec![],
            data: vec![],
            uploaded: vec![],
            #[cfg(all(target_os = "ios", target_abi = "sim"))]
            needs_metal_setup: backend == BackendKind::Metal,
            #[cfg(target_os = "android")]
            filter: None,
        }
    }

    pub(super) fn stats(&self) -> [u32; 2] {
        [self.groups.len() as u32, self.data.len() as u32]
    }
    pub(super) fn contains(&self, i: usize) -> bool {
        self.skip.get(i).copied().unwrap_or(false)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        poses: Option<&ShadowCache>,
        frame: &MaterialFrame,
        stride: usize,
        meshes: &HashMap<u32, ResidentMesh>,
        batches: &[InstancedBatch],
    ) {
        self.groups.clear();
        self.pending.clear();
        self.data.clear();
        self.skip.clear();
        let Some(cache) = poses else {
            return;
        };
        let Some(buffer) = cache.output() else {
            return;
        };
        self.skip.resize(batches.len(), false);
        for (i, b) in batches.iter().enumerate() {
            let off = frame.batch_slot[i] * stride;
            // Only opaque single-pose jobs. Never reorder transparency or cutouts.
            if cache.actor(i).is_some()
                && b.instance_count == 1
                && !frame.transparent.iter().any(|&(k, _)| k == i)
                && uniform(&frame.uniforms, off).pbr_params[3] < 0.
                && self.pending.len() < CAPACITY
            {
                self.pending.push(i);
            }
        }
        for &i in &self.pending {
            if self.skip[i] {
                continue;
            }
            let lead = &meshes[&batches[i].mesh_id.0];
            let slot = frame.batch_slot[i];
            let start = self.data.len();
            for &j in &self.pending {
                if j < i || self.skip[j] {
                    continue;
                }
                let other = &meshes[&batches[j].mesh_id.0];
                let id = frame.batch_slot[j];
                if lead.index_buffer != other.index_buffer
                    || lead.index_count != other.index_count
                    || frame.keys[slot] != frame.keys[id]
                    || frame.uniforms[slot * stride + 16..slot * stride + 64]
                        != frame.uniforms[id * stride + 16..id * stride + 64]
                    || frame.uniforms[slot * stride + 208..slot * stride + 288]
                        != frame.uniforms[id * stride + 208..id * stride + 288]
                {
                    continue;
                }
                self.data.push(Actor {
                    offsets: cache.actor(j).unwrap(),
                    paint: uniform(&frame.uniforms, id * stride),
                });
                self.skip[j] = true;
            }
            let count = self.data.len() - start;
            if count < 2 {
                self.skip[i] = false;
                self.data.truncate(start);
                continue;
            }
            // Keep the low bit as the reflection flag. The compacted
            // stream also needs the lead actor of each material group.
            #[cfg(target_os = "android")]
            for row in &mut self.data[start..] {
                row.offsets[3] |= (start as u32) << 1;
            }
            self.groups.push(Group {
                lead: i,
                start: start as u32,
                count: count as u32,
            });
        }
        if self.data.is_empty() {
            return;
        }
        let bytes = bytemuck::cast_slice::<Actor, u8>(&self.data);
        if bytemuck::cast_slice::<Actor, u8>(&self.uploaded) != bytes {
            queue.write_buffer(&self.rows, 0, bytes);
            self.uploaded.clone_from(&self.data);
        }
        if self.binding.as_ref().is_none_or(|(b, _)| b != buffer) {
            self.binding = Some((
                buffer.clone(),
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    layout: &self.layout,
                    label: Some("Animated instance data"),
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: buffer.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: self.rows.as_entire_binding(),
                        },
                    ],
                }),
            ));
        }
    }
    #[cfg(target_os = "android")]
    pub(super) fn coverage_stats(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Option<[u32; 3]> {
        self.filter
            .as_ref()?
            .stats(device, queue, self.groups.iter().map(|g| g.start))
    }

    #[cfg(target_os = "android")]
    pub(super) fn coverage(
        &mut self,
        device: &wgpu::Device,
        camera: &wgpu::Buffer,
        meshes: &HashMap<u32, ResidentMesh>,
        batches: &[InstancedBatch],
        grid: Option<coverage::Grid>,
    ) -> Option<&coverage::Coverage> {
        let Some(grid) = grid.filter(|_| !self.groups.is_empty()) else {
            self.filter = None;
            return None;
        };
        let lead = &meshes[&batches[self.groups[0].lead].mesh_id.0];
        if self.groups.iter().any(|group| {
            let mesh = &meshes[&batches[group.lead].mesh_id.0];
            mesh.index_buffer != lead.index_buffer || mesh.index_count != lead.index_count
        }) {
            self.filter = None;
            return None;
        }
        let poses = &self.binding.as_ref().unwrap().0;
        let count = self.data.len() as u32;
        if !self
            .filter
            .as_ref()
            .is_some_and(|f| f.matches(&lead.index_buffer, poses, lead.index_count, count, grid))
        {
            self.filter = coverage::Coverage::new(
                device,
                camera,
                &self.rows,
                poses,
                &lead.index_buffer,
                lead.index_count,
                count,
                grid,
            );
        }
        self.filter.as_ref()
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw(
        &self,
        device: &wgpu::Device,
        three_directional: bool,
        pass: &mut wgpu::RenderPass<'_>,
        frame: &MaterialFrame,
        meshes: &HashMap<u32, ResidentMesh>,
        bindings: &HashMap<MaterialTextureKey, wgpu::BindGroup>,
        global: &wgpu::BindGroup,
        stride: u64,
        batches: &[InstancedBatch],
    ) {
        if self.groups.is_empty() {
            return;
        }

        if instance_offsets() {
            pass.set_vertex_buffer(0, self.rows.slice(..));
        }
        for group in &self.groups {
            let mesh = &meshes[&batches[group.lead].mesh_id.0];
            let slot = frame.batch_slot[group.lead];
            let material = &bindings[&frame.keys[slot]];
            let double = self.data[group.start as usize].paint.clearcoat_params[2] > 0.;
            // prepare() compares bytes 16..64 of every material in this group,
            // including the entire flag word at byte offset 60.
            let mask = self.data[group.start as usize].paint.clearcoat_params[3];
            pass.set_pipeline(self.pipelines[double as usize].animated(
                device,
                three_directional,
                mask,
            ));
            pass.set_bind_group(0, global, &[0]);
            pass.set_bind_group(1, material, &[slot as u32 * stride as u32]);
            pass.set_bind_group(2, &self.binding.as_ref().unwrap().1, &[]);
            #[cfg(target_os = "android")]
            if let Some(filter) = &self.filter {
                filter.draw(pass, group.start);
                continue;
            }
            pass.set_index_buffer(mesh.index_buffer.slice(..), mesh.format);
            pass.draw_indexed(
                0..mesh.index_count,
                0,
                group.start..group.start + group.count,
            );
        }
    }
}
fn uniform(bytes: &[u8], off: usize) -> MaterialUniform {
    bytemuck::pod_read_unaligned(&bytes[off..off + size_of::<MaterialUniform>()])
}
