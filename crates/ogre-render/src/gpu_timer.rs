//! Nonblocking timestamps for the four GPU passes. All query writes happen at
//! pass boundaries, using only the portable TIMESTAMP_QUERY feature.
use std::sync::{
    atomic::{AtomicU8, Ordering},
    Arc,
};

const IDLE: u8 = 0;
const PENDING: u8 = 1;
const READY: u8 = 2;
const FAILED: u8 = 3;
const QUERIES: u32 = 8;
const SIZE: u64 = QUERIES as u64 * 8;

/// Pass durations in milliseconds. Omitted passes are zero. Durations exclude
/// queue latency, presentation and work between passes. Hardware or browser
/// timestamp resolution may round short passes to zero.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GpuTimings {
    pub frame: u64,
    pub pre_skin_ms: f64,
    pub shadow_ms: f64,
    pub scene_ms: f64,
    pub post_ms: f64,
}

// Put optional passes last. Only resolve the prefix written this frame.
pub(crate) enum RenderStage {
    Scene = 0,
    Post = 2,
    Shadow = 4,
}
const PRE_SKIN: u32 = 6;

impl GpuTimings {
    fn decode(frame: u64, bytes: &[u8], period_ns: f64) -> Option<Self> {
        let duration = |index: u32| {
            let offset = index as usize * 8;
            if offset >= bytes.len() {
                return Some(0.);
            }
            let ticks = |offset| u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap());
            // A device reset can make a pair non-monotonic. Drop the sample.
            let delta = ticks(offset + 8).checked_sub(ticks(offset))?;
            Some(delta as f64 * period_ns / 1e6)
        };
        Some(Self {
            frame,
            pre_skin_ms: duration(PRE_SKIN)?,
            shadow_ms: duration(RenderStage::Shadow as u32)?,
            scene_ms: duration(RenderStage::Scene as u32)?,
            post_ms: duration(RenderStage::Post as u32)?,
        })
    }
}

struct Readback {
    buffer: wgpu::Buffer,
    state: Arc<AtomicU8>,
    frame: u64,
    size: u64,
}

pub(crate) struct GpuTimer {
    queries: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    slots: [Readback; 3],
    period_ns: f64,
    frame: u64,
    latest: Option<GpuTimings>,
}

impl GpuTimer {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Option<Self> {
        if !device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
            return None;
        }
        let buffer = |label, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: SIZE,
                mapped_at_creation: false,
                usage,
            })
        };
        Some(Self {
            queries: device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("OgreWM pass boundaries"),
                ty: wgpu::QueryType::Timestamp,
                count: QUERIES,
            }),
            resolve: buffer(
                "OgreWM timestamp resolve",
                wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
            ),
            slots: std::array::from_fn(|_| Readback {
                buffer: buffer(
                    "OgreWM timestamp staging",
                    wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                ),
                state: Arc::new(AtomicU8::new(IDLE)),
                frame: 0,
                size: 0,
            }),
            period_ns: f64::from(queue.get_timestamp_period()),
            frame: 0,
            latest: None,
        })
    }

    pub fn collect(&mut self) -> Option<GpuTimings> {
        for slot in &mut self.slots {
            match slot.state.load(Ordering::Acquire) {
                READY => {
                    let bytes = slot.buffer.slice(..slot.size).get_mapped_range();
                    if self.latest.is_none_or(|last| last.frame < slot.frame) {
                        if let Some(sample) = GpuTimings::decode(slot.frame, &bytes, self.period_ns)
                        {
                            self.latest = Some(sample);
                        }
                    }
                }
                FAILED => {}
                _ => continue,
            }
            slot.buffer.unmap();
            slot.state.store(IDLE, Ordering::Relaxed);
        }
        self.latest
    }

    pub fn begin(&mut self) -> Option<Recording<'_>> {
        self.collect();
        self.frame += 1;
        // Never drain or wait for an old map. A gap in the returned frame
        // sequence records that a sample was skipped.
        let slot = self
            .slots
            .iter_mut()
            .find(|s| s.state.load(Ordering::Relaxed) == IDLE)?;
        slot.frame = self.frame;
        slot.size = 0;
        Some(Recording {
            queries: &self.queries,
            resolve: &self.resolve,
            slot,
        })
    }
}

pub(crate) struct Recording<'a> {
    queries: &'a wgpu::QuerySet,
    resolve: &'a wgpu::Buffer,
    slot: &'a mut Readback,
}

impl<'a> Recording<'a> {
    pub fn render(&mut self, stage: RenderStage) -> wgpu::RenderPassTimestampWrites<'a> {
        let index = stage as u32;
        self.slot.size = self.slot.size.max(u64::from(index + 2) * 8);
        wgpu::RenderPassTimestampWrites {
            query_set: self.queries,
            beginning_of_pass_write_index: Some(index),
            end_of_pass_write_index: Some(index + 1),
        }
    }

    pub fn pre_skin(&mut self) -> wgpu::ComputePassTimestampWrites<'a> {
        self.slot.size = SIZE;
        wgpu::ComputePassTimestampWrites {
            query_set: self.queries,
            beginning_of_pass_write_index: Some(PRE_SKIN),
            end_of_pass_write_index: Some(PRE_SKIN + 1),
        }
    }

    pub fn resolve(&self, encoder: &mut wgpu::CommandEncoder) {
        encoder.resolve_query_set(
            self.queries,
            0..(self.slot.size / 8) as u32,
            self.resolve,
            0,
        );
        encoder.copy_buffer_to_buffer(self.resolve, 0, &self.slot.buffer, 0, self.slot.size);
    }

    pub fn submitted(self) {
        let state = Arc::clone(&self.slot.state);
        state.store(PENDING, Ordering::Relaxed);
        self.slot
            .buffer
            .slice(..self.slot.size)
            .map_async(wgpu::MapMode::Read, move |result| {
                state.store(
                    if result.is_ok() { READY } else { FAILED },
                    Ordering::Release,
                );
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn optional_passes_and_period_conversion() {
        let data = [100_u64, 200, 50, 250, 300, 600, 400, 800].map(u64::to_le_bytes);
        let bytes = data.as_flattened();
        let times = GpuTimings::decode(7, bytes, 2.5).unwrap();
        assert_eq!(
            times,
            GpuTimings {
                frame: 7,
                pre_skin_ms: 0.001,
                shadow_ms: 0.00075,
                scene_ms: 0.00025,
                post_ms: 0.0005
            }
        );
        let sparse = GpuTimings::decode(8, &bytes[..32], 1.).unwrap();
        assert_eq!((sparse.shadow_ms, sparse.pre_skin_ms), (0., 0.));
        let out_of_order = [500_u64, 8].map(u64::to_le_bytes);
        assert!(GpuTimings::decode(9, out_of_order.as_flattened(), 1.).is_none());
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn pass_timestamps_read_back_and_reuse_slots_without_stale_optional_passes() {
        let instance = wgpu::Instance::default();
        let Some(adapter) = pollster::block_on(instance.request_adapter(&Default::default()))
        else {
            eprintln!("GPU timing integration skipped: no adapter");
            return;
        };
        let available = adapter.features() & wgpu::Features::TIMESTAMP_QUERY;
        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                required_features: available,
                required_limits: wgpu::Limits::downlevel_defaults(),
                ..Default::default()
            },
            None,
        ))
        .unwrap();
        let mut timer = GpuTimer::new(&device, &queue);
        assert_eq!(timer.is_some(), !available.is_empty());
        let Some(ref mut timer) = timer else {
            eprintln!("GPU timing fallback verified: timestamps unsupported");
            return;
        };
        assert!(timer.collect().is_none());
        // Simulate a slow callback for every slot. Drawing must proceed unmeasured.
        for slot in &timer.slots {
            slot.state.store(PENDING, Ordering::Relaxed);
        }
        assert!(timer.begin().is_none());
        for slot in &timer.slots {
            slot.state.store(IDLE, Ordering::Relaxed);
        }
        let target = device
            .create_texture(&wgpu::TextureDescriptor {
                label: None,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                size: wgpu::Extent3d {
                    width: 8,
                    height: 8,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                view_formats: &[],
            })
            .create_view(&Default::default());
        for frame in 2..=6 {
            let mut encoder = device.create_command_encoder(&Default::default());
            let mut timing = timer.begin().unwrap();
            if frame == 2 {
                let _pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: None,
                    timestamp_writes: Some(timing.pre_skin()),
                });
            }
            for stage in [RenderStage::Shadow, RenderStage::Scene, RenderStage::Post] {
                if frame > 3 && matches!(stage, RenderStage::Shadow) {
                    continue;
                }
                let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &target,
                        resolve_target: None,
                        ops: wgpu::Operations::default(),
                    })],
                    timestamp_writes: Some(timing.render(stage)),
                    ..Default::default()
                });
            }
            // Native Metal in wgpu 24 can resolve an earlier set of counters
            // when a clear is still in flight. The browser WebGPU renderer
            // does not use that backend. Fence only this native test fixture.
            if adapter.get_info().backend == wgpu::Backend::Metal {
                queue.submit([encoder.finish()]);
                let _ = device.poll(wgpu::Maintain::Wait);
                encoder = device.create_command_encoder(&Default::default());
            }
            timing.resolve(&mut encoder);
            queue.submit([encoder.finish()]);
            timing.submitted();
            // Only the test waits for completion. Production never waits.
            let _ = device.poll(wgpu::Maintain::Wait);
            let sample = timer.collect().unwrap();
            assert_eq!(sample.frame, frame);
            assert!(sample.scene_ms.is_finite() && sample.post_ms.is_finite());
            if frame > 2 {
                assert_eq!(sample.pre_skin_ms, 0.);
            }
            if frame > 3 {
                assert_eq!(sample.shadow_ms, 0.);
            }
        }
    }
}
