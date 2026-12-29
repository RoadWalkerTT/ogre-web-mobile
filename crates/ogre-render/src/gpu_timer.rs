//! Nonblocking GPU stage timings. Android Vulkan can timestamp the encoder
//! immediately before compute. All other boundaries use portable pass writes.
use std::sync::{
    atomic::{AtomicU8, Ordering},
    Arc,
};

const IDLE: u8 = 0;
const PENDING: u8 = 1;
const READY: u8 = 2;
const FAILED: u8 = 3;
const QUERIES: u32 = 12;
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

/// Detailed timings for the same frame returned by `gpu_times()`.
/// Durations are milliseconds. A missing optional pass yields `None`. An
/// observed zero means the device reported equal timestamps for the pair.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GpuProfile {
    /// The original four counters, including visibility in scene time.
    pub times: GpuTimings,
    /// Scene render pass alone, excluding visibility compute.
    pub main_ms: f64,
    /// GPU triangle filtering, when enabled on Android Vulkan.
    pub visibility_ms: Option<f64>,
    /// Span from the prefilter through the additive upsample, before compositing.
    pub bloom_ms: Option<f64>,
    /// Whether the pre-skin compute pass was recorded.
    pub pre_skin_recorded: bool,
    /// Cumulative samples lost to full readback slots, map errors or invalid timestamps.
    /// Reading only the latest result may also skip older completed samples.
    pub skipped_frames: u64,
}

#[derive(Clone, Copy)]
pub(crate) enum RenderStage {
    Scene,
    Post,
    Shadow,
    Bloom,
}
const PRE_SKIN: usize = 4;
const VISIBILITY: usize = 5;

// Record pairs consecutively, in execution order. Keep the map with its
// readback slot, so a frame with bloom but no shadows never resolves holes
// or decodes timestamps left by a different frame.
#[derive(Clone, Copy, Default)]
struct Layout {
    indices: [u8; QUERIES as usize / 2],
    count: u8,
}

impl Layout {
    fn allocate(&mut self, stage: usize) -> u32 {
        debug_assert_eq!(self.indices[stage], 0);
        let first = self.count;
        self.count += 2;
        self.indices[stage] = first + 1;
        first.into()
    }

    fn size(&self) -> u64 {
        u64::from(self.count) * 8
    }

    fn decode(&self, frame: u64, bytes: &[u8], period_ns: f64) -> Option<GpuProfile> {
        if bytes.len() as u64 != self.size() || !period_ns.is_finite() || period_ns <= 0. {
            return None;
        }
        let pair = |stage: usize| {
            let offset = usize::from(self.indices[stage].checked_sub(1)?) * 8;
            let tick = |i| u64::from_le_bytes(bytes[i..i + 8].try_into().unwrap());
            Some((tick(offset), tick(offset + 8)))
        };
        let span = |(start, end): (u64, u64)| {
            // Reject device resets. Subtract ticks before converting to floating point.
            Some(end.checked_sub(start)? as f64 * period_ns / 1e6)
        };
        let optional = |stage| match pair(stage) {
            Some(ticks) => Some(Some(span(ticks)?)),
            None => Some(None),
        };
        // A retained rigid frame encodes only the final composite. Keep its
        // actual timestamp and do not carry over any earlier scene samples.
        let main = match pair(RenderStage::Scene as usize) {
            Some(main) => main,
            None if self.size() == 16 && pair(RenderStage::Post as usize).is_some() => (0, 0),
            None => return None,
        };
        let start = pair(VISIBILITY).map_or(main.0, |v| v.0);
        let pre_skin = optional(PRE_SKIN)?;
        Some(GpuProfile {
            times: GpuTimings {
                frame,
                pre_skin_ms: pre_skin.unwrap_or_default(),
                shadow_ms: optional(RenderStage::Shadow as usize)?.unwrap_or_default(),
                scene_ms: span((start, main.1))?,
                post_ms: span(pair(RenderStage::Post as usize)?)?,
            },
            main_ms: span(main)?,
            visibility_ms: optional(VISIBILITY)?,
            bloom_ms: optional(RenderStage::Bloom as usize)?,
            pre_skin_recorded: pre_skin.is_some(),
            skipped_frames: 0,
        })
    }
}

struct Readback {
    buffer: wgpu::Buffer,
    state: Arc<AtomicU8>,
    frame: u64,
    layout: Layout,
}

pub(crate) struct GpuTimer {
    queries: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    slots: [Readback; 3],
    period_ns: f64,
    encoder_compute_start: bool,
    frame: u64,
    latest: Option<GpuProfile>,
    skipped: u64,
}

impl GpuTimer {
    /// Encoder writes are optional and require the base query capability.
    pub fn features(available: wgpu::Features, android_vulkan: bool) -> wgpu::Features {
        let base = available & wgpu::Features::TIMESTAMP_QUERY;
        if android_vulkan && !base.is_empty() {
            base | (available & wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS)
        } else {
            base
        }
    }

    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Option<Self> {
        if !device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
            return None;
        }
        let period_ns = f64::from(queue.get_timestamp_period());
        if !period_ns.is_finite() || period_ns <= 0. {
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
                layout: Layout::default(),
            }),
            period_ns,
            encoder_compute_start: device
                .features()
                .contains(wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS),
            frame: 0,
            latest: None,
            skipped: 0,
        })
    }

    pub fn collect(&mut self) -> Option<GpuTimings> {
        self.collect_profile().map(|sample| sample.times)
    }

    pub fn collect_profile(&mut self) -> Option<GpuProfile> {
        for slot in &mut self.slots {
            match slot.state.load(Ordering::Acquire) {
                READY => {
                    let bytes = slot.buffer.slice(..slot.layout.size()).get_mapped_range();
                    if let Some(sample) = slot.layout.decode(slot.frame, &bytes, self.period_ns) {
                        if self.latest.is_none_or(|last| last.times.frame < slot.frame) {
                            self.latest = Some(sample);
                        }
                    } else {
                        self.skipped += 1;
                    }
                }
                FAILED => self.skipped += 1,
                _ => continue,
            }
            slot.buffer.unmap();
            slot.state.store(IDLE, Ordering::Relaxed);
        }
        self.latest.map(|sample| GpuProfile {
            skipped_frames: self.skipped,
            ..sample
        })
    }

    pub fn begin(&mut self) -> Option<Recording<'_>> {
        self.collect();
        self.frame += 1;
        // Never drain or wait for an old map. A gap in the returned frame
        // sequence records that a sample was skipped.
        let Some(slot) = self
            .slots
            .iter_mut()
            .find(|s| s.state.load(Ordering::Relaxed) == IDLE)
        else {
            self.skipped += 1;
            return None;
        };
        slot.frame = self.frame;
        slot.layout = Layout::default();
        Some(Recording {
            queries: &self.queries,
            resolve: &self.resolve,
            encoder_compute_start: self.encoder_compute_start,
            slot,
        })
    }
}

pub(crate) struct Recording<'a> {
    queries: &'a wgpu::QuerySet,
    resolve: &'a wgpu::Buffer,
    slot: &'a mut Readback,
    encoder_compute_start: bool,
}

impl<'a> Recording<'a> {
    pub fn render(&mut self, stage: RenderStage) -> wgpu::RenderPassTimestampWrites<'a> {
        let index = self.slot.layout.allocate(stage as usize);
        wgpu::RenderPassTimestampWrites {
            query_set: self.queries,
            beginning_of_pass_write_index: Some(index),
            end_of_pass_write_index: Some(index + 1),
        }
    }

    pub fn pre_skin(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
    ) -> wgpu::ComputePassTimestampWrites<'a> {
        self.compute(encoder, PRE_SKIN)
    }

    #[cfg(any(target_os = "android", test))]
    pub fn visibility(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
    ) -> wgpu::ComputePassTimestampWrites<'a> {
        self.compute(encoder, VISIBILITY)
    }

    fn compute(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        stage: usize,
    ) -> wgpu::ComputePassTimestampWrites<'a> {
        let index = self.slot.layout.allocate(stage);
        // Android GFXStream can collapse both compute pass timestamps onto
        // the end tick, hiding the dispatch in the gap after the prior pass.
        // Moving only the start write out of the pass retains the query pair
        // without an extra pass, queue submission or synchronization point.
        let beginning_of_pass_write_index =
            if cfg!(any(target_os = "android", test)) && self.encoder_compute_start {
                encoder.write_timestamp(self.queries, index);
                None
            } else {
                Some(index)
            };
        wgpu::ComputePassTimestampWrites {
            query_set: self.queries,
            beginning_of_pass_write_index,
            end_of_pass_write_index: Some(index + 1),
        }
    }

    pub fn resolve(&self, encoder: &mut wgpu::CommandEncoder) {
        encoder.resolve_query_set(
            self.queries,
            0..u32::from(self.slot.layout.count),
            self.resolve,
            0,
        );
        encoder.copy_buffer_to_buffer(
            self.resolve,
            0,
            &self.slot.buffer,
            0,
            self.slot.layout.size(),
        );
    }

    pub fn submitted(self) {
        let state = Arc::clone(&self.slot.state);
        state.store(PENDING, Ordering::Relaxed);
        self.slot.buffer.slice(..self.slot.layout.size()).map_async(
            wgpu::MapMode::Read,
            move |result| {
                state.store(
                    if result.is_ok() { READY } else { FAILED },
                    Ordering::Release,
                );
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compute_start_requires_both_features_on_android_vulkan() {
        let base = wgpu::Features::TIMESTAMP_QUERY;
        let encoder = wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
        assert_eq!(GpuTimer::features(base | encoder, true), base | encoder);
        assert_eq!(GpuTimer::features(base | encoder, false), base);
        assert_eq!(GpuTimer::features(base, true), base);
        assert!(GpuTimer::features(encoder, true).is_empty());
        assert!(GpuTimer::features(wgpu::Features::empty(), false).is_empty());
    }

    #[test]
    fn optional_passes_and_period_conversion() {
        let mut layout = Layout::default();
        for stage in [
            PRE_SKIN,
            RenderStage::Shadow as usize,
            VISIBILITY,
            RenderStage::Scene as usize,
            RenderStage::Bloom as usize,
            RenderStage::Post as usize,
        ] {
            layout.allocate(stage);
        }
        let data = [
            100_u64, 100, 200, 500, 600, 800, 900, 1200, 1250, 1650, 1700, 1800,
        ]
        .map(u64::to_le_bytes);
        let bytes = data.as_flattened();
        let sample = layout.decode(7, bytes, 2.5).unwrap();
        assert_eq!(
            sample.times,
            GpuTimings {
                frame: 7,
                pre_skin_ms: 0.,
                shadow_ms: 0.00075,
                scene_ms: 0.0015,
                post_ms: 0.00025,
            }
        );
        assert!(sample.pre_skin_recorded);
        assert_eq!(sample.main_ms, 0.00075);
        assert_eq!(sample.visibility_ms, Some(0.0005));
        assert_eq!(sample.bloom_ms, Some(0.001));
        assert!(layout.decode(8, &bytes[..32], 1.).is_none());
        assert!(layout.decode(8, bytes, f64::NAN).is_none());
        let mut invalid = data;
        invalid[5] = 599_u64.to_le_bytes();
        assert!(layout.decode(9, invalid.as_flattened(), 1.).is_none());
    }

    #[test]
    fn retained_frame_has_only_compositor_time() {
        let mut layout = Layout::default();
        layout.allocate(RenderStage::Post as usize);
        let bytes = [3_u64, 5].map(u64::to_le_bytes);
        let sample = layout.decode(4, bytes.as_flattened(), 1e6).unwrap();
        assert_eq!(sample.times.scene_ms, 0.);
        assert_eq!(sample.main_ms, 0.);
        assert_eq!(sample.times.post_ms, 2.);
        assert_eq!(sample.bloom_ms, None);
        assert_eq!(sample.times.shadow_ms, 0.);
    }

    #[test]
    fn bloom_without_shadows_uses_a_contiguous_query_range() {
        let mut layout = Layout::default();
        for (stage, index) in [
            (RenderStage::Scene, 0),
            (RenderStage::Bloom, 2),
            (RenderStage::Post, 4),
        ] {
            assert_eq!(layout.allocate(stage as usize), index);
        }
        let bytes = [1_u64, 3, 4, 7, 8, 10].map(u64::to_le_bytes);
        let sample = layout.decode(3, bytes.as_flattened(), 1e6).unwrap();
        assert_eq!(sample.times.scene_ms, sample.main_ms);
        assert_eq!(sample.bloom_ms, Some(3.));
        assert_eq!(sample.visibility_ms, None);
        assert!(!sample.pre_skin_recorded);
        assert_eq!(sample.times.shadow_ms, 0.);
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
        let available = GpuTimer::features(
            adapter.features(),
            adapter.get_info().backend == wgpu::Backend::Vulkan,
        );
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
                let stamps = timing.pre_skin(&mut encoder);
                let _pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: None,
                    timestamp_writes: Some(stamps),
                });
            }
            for stage in [
                RenderStage::Shadow,
                RenderStage::Scene,
                RenderStage::Bloom,
                RenderStage::Post,
            ] {
                if matches!(stage, RenderStage::Bloom) && frame != 5 {
                    continue;
                }
                if matches!(stage, RenderStage::Scene) && frame == 2 {
                    let stamps = timing.visibility(&mut encoder);
                    let _pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                        label: None,
                        timestamp_writes: Some(stamps),
                    });
                }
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
            let detail = timer.collect_profile().unwrap();
            assert_eq!(detail.times, sample);
            assert_eq!(detail.pre_skin_recorded, frame == 2);
            assert_eq!(detail.visibility_ms.is_some(), frame == 2);
            assert_eq!(detail.bloom_ms.is_some(), frame == 5);
            assert_eq!(detail.skipped_frames, 1);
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
