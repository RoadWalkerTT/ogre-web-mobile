//! Reject only triangles with no possible pixel-center coverage, preserving
//! source order and the full unfiltered index stream for every shadow tile.
use wgpu::{Buffer, BufferUsages as Usage, Device};
const LANES: u32 = 128;
const MAX_ACTORS: u32 = 32;
const ROW_BYTES: u64 = 304;
const DRAW_BYTES: u64 = 20;
const COUNT_BYTES: u64 = 4;
const BLOCK_BYTES: u64 = 20; // Four scalar mask words and a scalar prefix.
const EMIT_WIDTH: u32 = 8; // Contiguous source triangles per lane.

// A pixel-center grid in viewport coordinates. Even dimensions keep the
// half-integer sample grid unchanged under Y reflection. Disable on MSAA,
// unknown or oversized targets, where these bounds do not apply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Grid {
    width: u32,
    height: u32,
    bits: u32,
    fused: bool,
}

impl Grid {
    pub(super) fn for_surface(width: u32, height: u32, samples: u32, bits: u32) -> Option<Self> {
        let valid = |n: u32| (2..=2048).contains(&n) && n.is_multiple_of(2);
        (samples == 1 && bits >= 4 && valid(width) && valid(height)).then_some(Self {
            width,
            height,
            bits: bits.min(8),
            fused: option_env!("OGRE_ANDROID_VULKAN_COVERAGE") == Some("fused"),
        })
    }

    fn margin(self) -> f64 {
        // One complete raster grid step, plus the original projection
        // allowance. At four bits this is exactly the portable 0.07 px.
        1.0 / f64::from(1u32 << self.bits) + 0.0075
    }
}

pub(super) struct Coverage {
    grid: Grid,
    source: Buffer,
    poses: Buffer,
    count: u32,
    actors: u32,
    blocks: u32,
    project: Option<wgpu::ComputePipeline>,
    pipelines: [wgpu::ComputePipeline; 3],
    group: wgpu::BindGroup,
    compact: Buffer,
    scratch: Buffer,
}

impl Coverage {
    #[cfg(test)]
    pub fn test_indices(&self) -> &Buffer {
        &self.compact
    }

    pub fn matches(
        &self,
        indices: &Buffer,
        poses: &Buffer,
        count: u32,
        actors: u32,
        grid: Grid,
    ) -> bool {
        self.grid == grid
            && self.source == *indices
            && self.poses == *poses
            && self.count == count
            && self.actors == actors
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new(
        device: &Device,
        camera: &Buffer,
        rows: &Buffer,
        poses: &Buffer,
        indices: &Buffer,
        count: u32,
        actors: u32,
        grid: Grid,
    ) -> Option<Self> {
        let blocks = count.div_ceil(3 * LANES);
        let limits = device.limits();
        let size = u64::from(actors) * u64::from(count) * 4;
        if actors == 0
            || actors > MAX_ACTORS
            || blocks == 0
            || blocks > LANES * 8
            || !count.is_multiple_of(3)
            || u64::from(count) * 4 != indices.size()
            || !indices.usage().contains(Usage::STORAGE)
            || limits.max_storage_buffers_per_shader_stage < 4
            || limits.max_compute_workgroup_storage_size < LANES * 8
            || limits.max_uniform_buffer_binding_size < MAX_ACTORS * ROW_BYTES as u32
            || limits.max_compute_workgroup_size_x < LANES
            || limits.max_compute_invocations_per_workgroup < LANES
            || blocks > limits.max_compute_workgroups_per_dimension
            || actors > limits.max_compute_workgroups_per_dimension
            || size > limits.max_buffer_size
            || size > u64::from(limits.max_storage_buffer_binding_size)
        {
            return None;
        }
        let allocate = |label, size, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: usage | Usage::STORAGE,
                mapped_at_creation: false,
            })
        };
        let usage = if cfg!(test) {
            Usage::INDEX | Usage::COPY_SRC
        } else {
            Usage::INDEX
        };
        let compact = allocate("Coverage indices", size, usage);
        let scratch = allocate(
            "Coverage masks and draw commands",
            u64::from(MAX_ACTORS) * (DRAW_BYTES + COUNT_BYTES)
                + u64::from(blocks * actors) * BLOCK_BYTES,
            Usage::INDIRECT | Usage::COPY_SRC,
        );
        // Use the existing camera and actor rows. Only their first vec4/matrix
        // is accessed. Keep the uniform binding below the mobile 16 KiB limit.
        let resources = [
            (camera, 64),
            (rows, u64::from(MAX_ACTORS) * ROW_BYTES),
            (poses, poses.size()),
            (indices, indices.size()),
            (&scratch, scratch.size()),
            (&compact, size),
        ];
        let bindings = std::array::from_fn::<_, 6, _>(|i| wgpu::BindGroupLayoutEntry {
            binding: i as u32,
            visibility: wgpu::ShaderStages::COMPUTE,
            count: None,
            ty: wgpu::BindingType::Buffer {
                ty: if i < 2 {
                    wgpu::BufferBindingType::Uniform
                } else {
                    wgpu::BufferBindingType::Storage { read_only: i < 4 }
                },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Coverage bindings"),
            entries: &bindings,
        });
        let entries = std::array::from_fn::<_, 6, _>(|i| wgpu::BindGroupEntry {
            binding: i as u32,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer: resources[i].0,
                offset: 0,
                size: std::num::NonZeroU64::new(resources[i].1),
            }),
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &layout,
            entries: &entries,
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Coverage"),
            source: wgpu::ShaderSource::Wgsl(include_str!("coverage.wgsl").into()),
        });
        let constants = std::collections::HashMap::from([
            ("HALF_WIDTH".to_owned(), f64::from(grid.width) / 2.0),
            ("HALF_HEIGHT".to_owned(), f64::from(grid.height) / 2.0),
            ("MARGIN".to_owned(), grid.margin()),
            ("FUSED".to_owned(), f64::from(u8::from(grid.fused))),
        ]);
        let compile = |name| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(name),
                layout: Some(&pipeline_layout),
                module: &module,
                entry_point: Some(name),
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants: &constants,
                    ..Default::default()
                },
                cache: None,
            })
        };
        let project = (!grid.fused).then(|| compile("project"));
        let pipelines = ["classify", "scan", "emit"].map(compile);
        Some(Self {
            grid,
            project,
            source: indices.clone(),
            poses: poses.clone(),
            count,
            actors,
            blocks,
            pipelines,
            group,
            compact,
            scratch,
        })
    }
    pub fn encode(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        timestamp_writes: Option<wgpu::ComputePassTimestampWrites<'_>>,
    ) {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("Color coverage"),
            timestamp_writes,
        });
        pass.set_bind_group(0, &self.group, &[]);
        // Cached projection borrows the output allocation until emit.
        // Fused projection instead reads poses directly in classify, trading
        // repeated matrix multiplies for one less dispatch and storage barrier.
        if let Some(project) = &self.project {
            pass.set_pipeline(project);
            pass.dispatch_workgroups(self.blocks, self.actors, 1);
        }
        // Classification counts visible indices per actor. The scan builds
        // all material draw commands and prefixes in parallel. Each emit
        // lane walks the set bits of an eight-triangle window in order.
        let dispatches = [self.blocks, 1, self.blocks.div_ceil(EMIT_WIDTH)];
        for (pipeline, x) in self.pipelines.iter().zip(dispatches) {
            pass.set_pipeline(pipeline);
            pass.dispatch_workgroups(x, self.actors, 1);
        }
    }
    // One diagnostic readback after the final GPU drain. Never requested
    // from the render loop or the non-instrumented benchmark.
    pub fn stats(
        &self,
        device: &Device,
        queue: &wgpu::Queue,
        leads: impl Iterator<Item = u32>,
    ) -> Option<[u32; 3]> {
        let size = DRAW_BYTES * u64::from(self.actors);
        let read = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Completed coverage commands"),
            size,
            usage: Usage::MAP_READ | Usage::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(&self.scratch, 0, &read, 0, size);
        queue.submit([encoder.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        read.slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let _ = tx.send(result);
            });
        device.poll(wgpu::Maintain::Wait);
        rx.try_recv().ok()?.ok()?;
        let bytes = read.slice(..).get_mapped_range();
        let commands: &[u32] = bytemuck::cast_slice(&bytes);
        let drawn: u32 = leads.map(|id| commands[id as usize * 5] / 3).sum();
        Some([
            self.count / 3 * self.actors,
            drawn,
            (self.scratch.size() + self.compact.size()) as u32,
        ])
    }

    #[cfg(target_os = "android")]
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, lead: u32) {
        pass.set_index_buffer(self.compact.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed_indirect(&self.scratch, u64::from(lead) * DRAW_BYTES);
    }
}

#[cfg(test)]
mod tests;
