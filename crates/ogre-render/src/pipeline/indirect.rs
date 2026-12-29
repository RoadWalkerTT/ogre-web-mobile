//! Tighten the scene graph's conservative world AABBs for a large rigid
//! instance stream. Preserve draw boundaries and independently recompact
//! the mesh ranges touched by sparse instance uploads. The original stream
//! remains intact for picking, resource accounting and each shadow cascade.
use super::*;
use wgpu::BufferUsages as Usage;

const MIN: usize = 2048;
const MAX: usize = 16_384;
const LANES: u32 = 128;
// Match the shader's 32 indirect slots. Each draw rounds up by less than
// one workgroup, so even the most fragmented valid stream fits MAX_GROUPS.
const MAX_DRAWS: usize = 32;
const MAX_GROUPS: usize = MAX / LANES as usize + MAX_DRAWS;
const ARG_BYTES: u64 = 5 * 4;
const STRIDE: u64 = size_of::<StreamInstance>() as u64;
const _: () = assert!(STRIDE == 112);

pub(super) fn storage(backend: BackendKind, capacity: usize) -> Usage {
    if backend == BackendKind::WebGpu && (MIN..=MAX).contains(&capacity) {
        Usage::STORAGE
    } else {
        Usage::empty()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Draw {
    first: u32,
    count: u32,
    indices: u32,
}

#[derive(Default)]
pub(super) struct Visibility {
    pub unit: HashSet<u32>,
    pub filter: Option<Filter>,
    draws: Vec<Draw>,
}

impl Visibility {
    pub fn set_bounds(&mut self, id: u32, mesh: &MeshData) {
        if mesh
            .vertices
            .iter()
            .all(|v| v.position.iter().all(|x| x.abs() <= 0.5))
        {
            self.unit.insert(id);
        } else {
            self.unit.remove(&id);
        }
    }
}

impl PbrRenderer {
    pub(super) fn prepare_indirect(
        &mut self,
        batches: &[InstancedBatch],
        materials: &[PbrMaterial],
        camera: &CameraUniform,
        encoder: &mut wgpu::CommandEncoder,
    ) -> bool {
        let rows = self.stream_instances.len();
        // Keep the ordered direct path for small, non-contiguous, animated
        // or transparent workloads. Each merged range keeps its material,
        // vertex/index buffers and position in the draw order.
        if self.backend != BackendKind::WebGpu
            || !(MIN..=MAX).contains(&rows)
            || self.material_frame.opaque.len() != batches.len()
        {
            return false;
        }
        let draws = &mut self.visibility.draws;
        draws.clear();
        let mut cursor = 0;
        for (index, batch) in batches.iter().enumerate() {
            let merged = self.paint.end(index);
            if merged == Some(0) {
                continue;
            }
            let id = batch.mesh_id.0;
            let Some(end) =
                merged.or_else(|| batch.first_instance.checked_add(batch.instance_count))
            else {
                return false;
            };
            if draws.len() == MAX_DRAWS
                || batch.first_instance != cursor
                || end as usize > rows
                || end.saturating_sub(cursor) < LANES
                || batch.skin_index != 0
                || !self.paint.rigid.contains_key(&id)
                || !self.visibility.unit.contains(&id)
                || self.blend_weights.contains_key(&id)
                || materials
                    .get(batch.material_id.0 as usize)
                    .is_some_and(|m| m.double_sided || !matches!(m.alpha_mode, AlphaMode::Opaque))
            {
                return false;
            }
            let Some(mesh) = self
                .gpu_meshes
                .get(&id)
                .filter(|mesh| mesh.index_count != 0)
            else {
                return false;
            };
            draws.push(Draw {
                first: cursor,
                count: end - cursor,
                indices: mesh.index_count,
            });
            cursor = end;
        }
        if cursor as usize != rows {
            return false;
        }
        let filter = &mut self.visibility.filter;
        if filter.is_none() {
            *filter = Filter::new(&self.device, &self.camera_buffer, &self.instance_buffer);
        }
        let Some(filter) = filter else { return false };
        filter.encode(encoder, &self.queue, camera.view_proj, draws);
        true
    }
}

pub(super) struct Filter {
    pipelines: [wgpu::ComputePipeline; 2],
    group: wgpu::BindGroup,
    params: wgpu::Buffer,
    scratch: wgpu::Buffer,
    compact: wgpu::Buffer,
    view: Option<[[f32; 4]; 4]>,
    draws: Vec<Draw>,
    dirty: u32,
    dispatched: u32,
    jobs: Vec<[u32; 4]>,
}

impl Filter {
    fn new(device: &wgpu::Device, camera: &wgpu::Buffer, source: &wgpu::Buffer) -> Option<Self> {
        let limits = device.limits();
        let bytes = source.size();
        if !source.usage().contains(Usage::STORAGE)
            || bytes > u64::from(limits.max_storage_buffer_binding_size)
            || bytes > MAX as u64 * STRIDE
            || limits.max_compute_invocations_per_workgroup < LANES
            || limits.max_compute_workgroup_size_x < LANES
            || limits.max_compute_workgroups_per_dimension < MAX_GROUPS as u32
            || limits.max_uniform_buffer_binding_size < MAX_GROUPS as u32 * 16
            || limits.max_compute_workgroup_storage_size < 32
            || limits.max_storage_buffers_per_shader_stage < 3
        {
            return None;
        }
        let alloc = |label, size, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let params = alloc(
            "OgreWM indirect sizes",
            MAX_GROUPS as u64 * 16,
            Usage::UNIFORM | Usage::COPY_DST,
        );
        let scratch = alloc(
            "OgreWM indirect command and visibility",
            ARG_BYTES * MAX_DRAWS as u64 + 16 * MAX_GROUPS as u64,
            Usage::STORAGE | Usage::INDIRECT | Usage::COPY_SRC,
        );
        let compact = alloc(
            "OgreWM visible instances",
            bytes,
            Usage::STORAGE
                | Usage::VERTEX
                | if cfg!(test) {
                    Usage::COPY_SRC
                } else {
                    Usage::empty()
                },
        );
        let entries = std::array::from_fn::<_, 5, _>(|i| wgpu::BindGroupLayoutEntry {
            binding: i as u32,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: if i < 2 {
                    wgpu::BufferBindingType::Uniform
                } else {
                    wgpu::BufferBindingType::Storage { read_only: i == 2 }
                },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        });
        let bindings = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &entries,
        });
        let buffers = [camera, &params, source, &scratch, &compact];
        let entries = std::array::from_fn::<_, 5, _>(|i| wgpu::BindGroupEntry {
            binding: i as u32,
            resource: buffers[i].as_entire_binding(),
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &bindings,
            entries: &entries,
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[&bindings],
            push_constant_ranges: &[],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("OgreWM oriented-box visibility"),
            source: wgpu::ShaderSource::Wgsl(include_str!("indirect.wgsl").into()),
        });
        let pipelines = ["classify", "scatter"].map(|name| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(name),
                layout: Some(&layout),
                module: &module,
                entry_point: Some(name),
                compilation_options: Default::default(),
                cache: None,
            })
        });
        Some(Self {
            pipelines,
            group,
            params,
            scratch,
            compact,
            view: None,
            draws: Vec::new(),
            dirty: 0,
            dispatched: 0,
            jobs: Vec::new(),
        })
    }

    pub fn invalidate(&mut self) {
        self.view = None;
        self.draws.clear();
        self.dirty = 0;
    }

    // Source offsets are byte ranges from InstanceUploads. A merged sparse
    // transfer can span more than one draw. Mark all intersecting ranges.
    pub fn mark_write(&mut self, start: usize, len: usize) {
        let end = start + len;
        for (slot, draw) in self.draws.iter().enumerate() {
            let a = draw.first as usize * STRIDE as usize;
            let b = a + draw.count as usize * STRIDE as usize;
            if a < end && start < b {
                self.dirty |= 1 << slot;
            }
        }
    }

    fn encode(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        queue: &wgpu::Queue,
        view: [[f32; 4]; 4],
        draws: &[Draw],
    ) {
        let changed = self.draws != draws;
        if changed || self.view != Some(view) {
            self.dirty = u32::MAX >> (MAX_DRAWS - draws.len());
        }
        if self.dirty == 0 {
            return;
        }
        if changed || self.dispatched != self.dirty {
            self.draws.clear();
            self.draws.extend_from_slice(draws);
            self.jobs.clear();
            for (slot, draw) in draws.iter().enumerate() {
                if self.dirty & (1 << slot) != 0 {
                    for block in 0..draw.count.div_ceil(LANES) {
                        self.jobs.push([
                            draw.first,
                            draw.count,
                            draw.indices,
                            (slot as u32) << 8 | block,
                        ]);
                    }
                }
            }
            queue.write_buffer(&self.params, 0, bytemuck::cast_slice(&self.jobs));
            self.dispatched = self.dirty;
        }
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("OgreWM stable instance compaction"),
            timestamp_writes: None,
        });
        pass.set_bind_group(0, &self.group, &[]);
        for pipeline in &self.pipelines {
            pass.set_pipeline(pipeline);
            pass.dispatch_workgroups(self.jobs.len() as u32, 1, 1);
        }
        self.view = Some(view);
        self.dirty = 0;
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, first: u32) {
        // Bind the output segment directly. Indirect firstInstance stays
        // zero, including on adapters without INDIRECT_FIRST_INSTANCE.
        let slot = self
            .draws
            .binary_search_by_key(&first, |d| d.first)
            .unwrap();
        let start = u64::from(first) * STRIDE;
        let end = start + u64::from(self.draws[slot].count) * STRIDE;
        pass.set_vertex_buffer(1, self.compact.slice(start..end));
        pass.draw_indexed_indirect(&self.scratch, slot as u64 * ARG_BYTES);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::WgpuContext;
    use ogre_core::Vec3;

    #[test]
    fn limit_storage_to_webgpu_and_validate_replaced_bounds() {
        assert_eq!(storage(BackendKind::WebGpu, MIN), Usage::STORAGE);
        assert_eq!(storage(BackendKind::WebGl2, MIN), Usage::empty());
        assert_eq!(storage(BackendKind::Vulkan, MAX), Usage::empty());
        assert_eq!(storage(BackendKind::WebGpu, MIN / 2), Usage::empty());
        assert_eq!(storage(BackendKind::WebGpu, MAX * 2), Usage::empty());
        let mut state = Visibility::default();
        let mut mesh = MeshData::unit_cube("synthetic");
        state.set_bounds(5, &mesh);
        assert!(state.unit.contains(&5));
        mesh.vertices[0].position[0] = -0.501;
        state.set_bounds(5, &mesh);
        assert!(!state.unit.contains(&5));
    }

    #[test]
    fn gpu_indirect_is_stable_across_mask_edges_empty_draws_and_camera_changes() {
        let Ok(ctx) = pollster::block_on(WgpuContext::initialize(&RenderConfig::default(), None))
        else {
            assert!(std::env::var_os("OGRE_REQUIRE_GPU_TESTS").is_none());
            return;
        };
        let device = &ctx.device;
        let queue = &ctx.queue;
        // Partial final workgroup, several all-clipped blocks and coplanar
        // transforms distinguished by their per-instance paint data.
        let rows = (0..MIN + 17)
            .map(|i| {
                let m = if (128..384).contains(&i) {
                    Mat4::from_translation(Vec3::new(4., 0., 0.))
                } else {
                    match i % 7 {
                        0 => Mat4::from_translation(Vec3::new(1.5, 0., 0.)), // touches right plane
                        1 => Mat4::from_translation(Vec3::new(0., 0., -0.5)), // touches near
                        2 => Mat4::from_translation(Vec3::new(0., 0., 1.5)), // touches far
                        3 => Mat4::from_translation(Vec3::new(0., -1.6, 0.)), // clipped
                        4 => Mat4::from_translation(Vec3::new(0., 0., -1.)), // clipped
                        5 => Mat4::from_scale(Vec3::new(-2., 1., 0.5)),
                        _ => Mat4::IDENTITY,
                    }
                };
                StreamInstance {
                    transform: InstanceData::from_cols_array_2d(m.to_cols_array_2d()),
                    blend: [i as f32; 12],
                }
            })
            .collect::<Vec<_>>();
        let data = bytemuck::cast_slice(&rows);
        let source = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: data,
            usage: Usage::STORAGE,
        });
        let camera = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 64,
            usage: Usage::UNIFORM | Usage::COPY_DST,
            mapped_at_creation: false,
        });
        let Some(mut filter) = Filter::new(device, &camera, &source) else {
            assert!(std::env::var_os("OGRE_REQUIRE_GPU_TESTS").is_none());
            return;
        };
        let bytes = data.len() as u64;
        let read = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: bytes + 20,
            usage: Usage::MAP_READ | Usage::COPY_DST,
            mapped_at_creation: false,
        });
        let expected = rows
            .iter()
            .copied()
            .enumerate()
            .filter_map(|(i, row)| {
                (!(128..384).contains(&i) && !matches!(i % 7, 3 | 4)).then_some(row)
            })
            .collect::<Vec<_>>();
        for (offset, indices, visible) in [
            (0., 36, &expected[..]),
            (0., 36, &expected[..]),
            (20., 36, &[][..]),
            (0., 24, &expected[..]),
        ] {
            let view = Mat4::from_translation(Vec3::new(offset, 0., 0.)).to_cols_array_2d();
            queue.write_buffer(&camera, 0, bytemuck::bytes_of(&view));
            let mut encoder = device.create_command_encoder(&Default::default());
            filter.encode(
                &mut encoder,
                queue,
                view,
                &[Draw {
                    first: 0,
                    count: rows.len() as u32,
                    indices,
                }],
            );
            encoder.copy_buffer_to_buffer(&filter.scratch, 0, &read, 0, 20);
            encoder.copy_buffer_to_buffer(&filter.compact, 0, &read, 20, bytes);
            queue.submit([encoder.finish()]);
            let (tx, rx) = std::sync::mpsc::channel();
            read.slice(..)
                .map_async(wgpu::MapMode::Read, move |result| tx.send(result).unwrap());
            device.poll(wgpu::Maintain::Wait);
            rx.recv().unwrap().unwrap();
            {
                let mapped = read.slice(..).get_mapped_range();
                assert_eq!(
                    bytemuck::cast_slice::<_, u32>(&mapped[..20]),
                    &[indices, visible.len() as u32, 0, 0, 0]
                );
                assert!(mapped[20..].starts_with(bytemuck::cast_slice(visible)));
            }
            read.unmap();
        }
    }

    #[test]
    fn gpu_multi_draw_keeps_untouched_segments_across_sparse_edits() {
        let Ok(ctx) = pollster::block_on(WgpuContext::initialize(&RenderConfig::default(), None))
        else {
            assert!(std::env::var_os("OGRE_REQUIRE_GPU_TESTS").is_none());
            return;
        };
        let device = &ctx.device;
        let queue = &ctx.queue;
        let view = Mat4::IDENTITY.to_cols_array_2d();
        let camera = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::bytes_of(&view),
            usage: Usage::UNIFORM,
        });
        // Exercise all 32 command slots, including 31 partial blocks.
        let draws: Vec<_> = (0..MAX_DRAWS as u32)
            .map(|slot| {
                let first = 129 * slot;
                Draw {
                    first,
                    count: if slot + 1 == MAX_DRAWS as u32 {
                        MAX as u32 - first
                    } else {
                        129
                    },
                    indices: 3 * (slot + 1),
                }
            })
            .collect();
        let row = |i, visible| StreamInstance {
            transform: InstanceData::from_cols_array_2d(if visible {
                view
            } else {
                Mat4::from_translation(Vec3::new(-5., 0., 0.)).to_cols_array_2d()
            }),
            blend: [i as f32; 12],
        };
        let mut rows: Vec<_> = (0..MAX).map(|i| row(i, i % 3 == 0 && i >= 129)).collect();
        let source = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::cast_slice(&rows),
            usage: Usage::STORAGE | Usage::COPY_DST,
        });
        let Some(mut filter) = Filter::new(device, &camera, &source) else {
            assert!(std::env::var_os("OGRE_REQUIRE_GPU_TESTS").is_none());
            return;
        };
        let args = ARG_BYTES * MAX_DRAWS as u64;
        let read = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: args + source.size(),
            usage: Usage::MAP_READ | Usage::COPY_DST,
            mapped_at_creation: false,
        });
        // Edit the last range, then a write crossing the first two ranges.
        // In particular, keep the other command slots and paint rows intact.
        for (edit, mask) in [(0..0, u32::MAX), (MAX - 1..MAX, 1 << 31), (128..130, 3)] {
            if !edit.is_empty() {
                for i in edit.clone() {
                    rows[i] = row(i, rows[i].transform.model_col3 != view[3]);
                }
                let offset = edit.start * STRIDE as usize;
                let bytes = bytemuck::cast_slice(&rows[edit]);
                filter.mark_write(offset, bytes.len());
                queue.write_buffer(&source, offset as u64, bytes);
            }
            let mut encoder = device.create_command_encoder(&Default::default());
            filter.encode(&mut encoder, queue, view, &draws);
            assert_eq!(filter.dispatched, mask);
            assert!(filter.jobs.len() <= MAX_GROUPS);
            encoder.copy_buffer_to_buffer(&filter.scratch, 0, &read, 0, args);
            encoder.copy_buffer_to_buffer(&filter.compact, 0, &read, args, source.size());
            queue.submit([encoder.finish()]);
            let (tx, rx) = std::sync::mpsc::channel();
            read.slice(..)
                .map_async(wgpu::MapMode::Read, move |result| tx.send(result).unwrap());
            device.poll(wgpu::Maintain::Wait);
            rx.recv().unwrap().unwrap();
            {
                let mapped = read.slice(..).get_mapped_range();
                let cmd = bytemuck::cast_slice::<_, [u32; 5]>(&mapped[..args as usize]);
                for (slot, draw) in draws.iter().enumerate() {
                    let start = draw.first as usize;
                    let expected: Vec<_> = rows[start..start + draw.count as usize]
                        .iter()
                        .copied()
                        .filter(|x| x.transform.model_col3 == view[3])
                        .collect();
                    assert_eq!(cmd[slot], [draw.indices, expected.len() as u32, 0, 0, 0]);
                    let dst = args as usize + start * STRIDE as usize;
                    assert!(mapped[dst..].starts_with(bytemuck::cast_slice(&expected)));
                }
            }
            read.unmap();
        }
    }
}
