//! Transform large single-pose shadow casters once per frame. Per-batch output
//! ranges are disjoint even when the input vertex buffer is shared across skins.
use crate::pipeline::{GpuMesh, StreamInstance, StreamVertex};
use crate::{InstancedBatch, SkinUniform, PBR_WGSL_SOURCE};
use std::collections::HashMap;
use std::mem::{size_of, size_of_val};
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
const _: () = assert!(size_of::<StreamVertex>() == 116 && size_of::<StreamInstance>() == 112);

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

pub(crate) struct ShadowCache {
    pub pipeline: wgpu::RenderPipeline,
    compute: wgpu::ComputePipeline,
    compute_shared: wgpu::ComputePipeline,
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
    pub fn new(device: &wgpu::Device, pipeline: wgpu::RenderPipeline) -> Self {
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
                entry(8, Storage { read_only: true }, 4),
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
            size: STRIDE * MAX_JOBS as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            pipeline,
            compute: compute("prepare_shadows"),
            compute_shared: compute("prepare_shared"),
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

    pub fn invalidate(&mut self) {
        self.groups.clear()
    }

    pub fn output(&self) -> Option<&wgpu::Buffer> {
        self.positions.as_ref()
    }
    pub fn actor(&self, batch: usize) -> Option<[u32; 4]> {
        self.actor_offsets[batch]
    }

    pub fn positions(&self, batch: usize) -> Option<wgpu::BufferSlice<'_>> {
        let offset = self.offsets[batch]?;
        Some(self.positions.as_ref()?.slice(offset..))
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
        encoder: &mut wgpu::CommandEncoder,
        batches: &[InstancedBatch],
        meshes: &HashMap<u32, GpuMesh>,
        instances: &[StreamInstance],
        skin: &wgpu::Buffer,
        skin_stride: u64,
        timing: Option<&mut crate::gpu_timer::Recording<'_>>,
    ) {
        self.jobs.clear();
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
            if !src.usage().contains(wgpu::BufferUsages::STORAGE)
                || src.size() > self.input_limit
                || count + n > budget
                || (mesh.index_count as u64) < n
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
            self.bytes[off..off + size_of_val(&values)]
                .copy_from_slice(bytemuck::bytes_of(&values));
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
            self.positions = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("OgreWM shadow positions"),
                size,
                mapped_at_creation: false,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::STORAGE,
            }));
        }
        let output = self.positions.as_ref().unwrap();
        queue.write_buffer(
            &self.params,
            0,
            &self.bytes[..self.jobs.len() * STRIDE as usize],
        );
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("OgreWM shared shadow poses"),
            timestamp_writes: timing.map(|t| t.pre_skin()),
        });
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
        let input = init(bytemuck::bytes_of(&v), Usage::STORAGE);
        let skin = SkinUniform::from_matrices(&[Mat4::from_translation(Vec3::Y)]);
        let palette = init(bytemuck::bytes_of(&skin), Usage::UNIFORM);
        let model = Mat4::from_translation(Vec3::Z * 4.);
        let work = Params {
            instance: StreamInstance {
                transform: InstanceData::from_cols_array_2d(model.to_cols_array_2d()),
                blend: [0.5; 12],
            },
            start: 0,
            count: 1,
            pose_start: 1,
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
            let output = init(&[0; 64], Usage::STORAGE | Usage::COPY_SRC);
            let read = device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: 64,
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
            encoder.copy_buffer_to_buffer(&output, 0, &read, 0, 64);
            ctx.queue.submit([encoder.finish()]);
            read.slice(..)
                .map_async(wgpu::MapMode::Read, |result| result.unwrap());
            let _ = device.poll(wgpu::Maintain::Wait);
            let bytes = read.slice(..).get_mapped_range();
            let values: &[f32] = bytemuck::cast_slice(&bytes);
            assert_eq!(&values[..4], &[2., 3., 7., 1.]);
            if layout_kind != 0 {
                assert_eq!(values[4], 0.);
                assert!((values[5] - 1.).abs() < 1e-5);
                assert_eq!(&values[6..8], &[0., 0.25]);
                if layout_kind == 2 {
                    assert_eq!(&values[8..12], &[0.75, 0.5, 0.25, 1.]);
                } else {
                    assert_eq!(&values[8..12], &[0.; 4]);
                }
                assert_eq!(&values[12..], &[0.; 4]);
            } else if shared {
                assert_eq!(&values[4..8], &[2., 3., 3., 1.]);
                assert!((values[9] - 1.).abs() < 1e-5);
                assert_eq!(&values[11..], &[0.25, 0.75, 0.5, 0.25, 1.]);
            } else {
                assert_eq!(&values[4..], &[0.; 12]);
            }
        }
    }

    #[test]
    fn shader_offsets_match_stream_and_padded_job_layout() {
        // The compute shader indexes the source as tightly packed 32-bit words.
        assert_eq!(offset_of!(StreamVertex, vertex), 0);
        assert_eq!(offset_of!(ogre_assets::Vertex, position), 0);
        assert_eq!(offset_of!(ogre_assets::Vertex, normal), 3 * 4);
        assert_eq!(offset_of!(ogre_assets::Vertex, uv), 6 * 4);
        assert_eq!(offset_of!(StreamVertex, color), 14 * 4);
        assert_eq!(offset_of!(ogre_assets::Vertex, joints), 8 * 4);
        assert_eq!(offset_of!(ogre_assets::Vertex, weights), 10 * 4);
        assert_eq!(offset_of!(StreamVertex, displacements), 17 * 4);
        assert_eq!(size_of::<StreamVertex>(), 29 * 4);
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
