//! Android Vulkan streaming. The optional display worker requests only the current frame.
use super::BackendKind;
use std::ops::Range;
use wgpu::util::StagingBelt;

pub(super) fn enabled(backend: BackendKind) -> bool {
    cfg!(target_os = "android") && backend == BackendKind::Vulkan
}

pub(super) fn coverage_enabled() -> bool {
    cfg!(target_os = "android")
        && matches!(
            option_env!("OGRE_ANDROID_VULKAN_COVERAGE"),
            Some("1" | "portable")
        )
}

// Compacted indices pack the actor above the 20-bit vertex ID. Actor
// 16 and later exceed the 24-bit index range guaranteed on older hardware.
#[cfg(any(target_os = "android", test))]
fn supports_coverage(flags: wgpu::DownlevelFlags) -> bool {
    use wgpu::DownlevelFlags as Flags;
    flags.contains(
        Flags::COMPUTE_SHADERS | Flags::INDIRECT_EXECUTION | Flags::FULL_DRAW_INDEX_UINT32,
    )
}

// Opt in at SDK build time. The portable setting keeps the minimum
// precision margin for A/B checks against the same geometry.
#[cfg(target_os = "android")]
pub(super) fn subpixel_bits(adapter: &wgpu::Adapter) -> u32 {
    if !coverage_enabled() || !supports_coverage(adapter.get_downlevel_capabilities().flags) {
        return 0;
    }
    // SAFETY: read scalar limits from the borrowed Vulkan adapter.
    // No handles escape the callback and no wgpu locks are re-entered.
    unsafe {
        adapter.as_hal::<wgpu::hal::api::Vulkan, _, _>(|hal| {
            let Some(adapter) = hal else {
                return 0;
            };
            let limits = &adapter.physical_device_capabilities().properties().limits;
            if limits.standard_sample_locations == 0 || limits.sub_pixel_precision_bits < 4 {
                return 0;
            }
            if option_env!("OGRE_ANDROID_VULKAN_COVERAGE") == Some("portable") {
                4
            } else {
                limits.sub_pixel_precision_bits
            }
        })
    }
}

// Retry only acquisition. Do not submit the scene again or advance animation.
pub(super) fn acquire<T>(
    mut next: impl FnMut() -> Result<T, wgpu::SurfaceError>,
) -> Result<T, wgpu::SurfaceError> {
    match next() {
        Err(wgpu::SurfaceError::Timeout) => next(),
        result => result,
    }
}

// Only a real display image can cause a swapchain wait. With an
// offscreen target the entire frame and its copy can be submitted once.
pub(super) fn single_submit(mode: Option<&str>, offscreen: bool) -> bool {
    match mode {
        Some("1") => true,
        Some("adaptive") => offscreen,
        _ => false,
    }
}

pub(super) struct Capture {
    target: wgpu::Texture,
    pub view: wgpu::TextureView,
    pub snapshot: wgpu::Texture,
}

impl Capture {
    pub fn new(device: &wgpu::Device, config: &wgpu::SurfaceConfiguration) -> Self {
        let texture = |usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some("Vulkan offscreen frame"),
                size: wgpu::Extent3d {
                    width: config.width,
                    height: config.height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: config.format,
                usage,
                view_formats: &[],
            })
        };
        let target =
            texture(wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
        let view = target.create_view(&Default::default());
        let snapshot = texture(
            wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        Self {
            target,
            view,
            snapshot,
        }
    }

    pub fn copy(&self, encoder: &mut wgpu::CommandEncoder) {
        encoder.copy_texture_to_texture(
            self.target.as_image_copy(),
            self.snapshot.as_image_copy(),
            self.target.size(),
        );
    }
}

pub(super) struct VulkanFrame {
    pub capture: Option<Capture>,
    pub belt: StagingBelt,
    pub palettes: PaletteWrites,
    pub instances: Vec<u8>,
}

impl VulkanFrame {
    pub fn new() -> Self {
        Self {
            capture: None,
            // A crowd of 48 full joint palettes plus typical per-instance data.
            // The belt allocates lazily and grows for larger frames.
            belt: StagingBelt::new(224 * 1024),
            palettes: PaletteWrites::default(),
            instances: Vec::new(),
        }
    }

    pub fn upload_instances(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        buffer: &wgpu::Buffer,
        bytes: &[u8],
    ) {
        if bytes.is_empty() || bytes == self.instances {
            return;
        }
        // Bound the extra mirror. Replacing the destination invalidates it.
        self.instances.clear();
        if bytes.len() <= 64 * 1024 {
            self.instances.extend_from_slice(bytes);
        }
        self.belt
            .write_buffer(
                encoder,
                buffer,
                0,
                wgpu::BufferSize::new(bytes.len() as u64).unwrap(),
                device,
            )
            .copy_from_slice(bytes);
    }
}

// Keep a CPU mirror so spans can include unmodified slots and alignment padding.
// Avoid a giant transfer when only two distant skeletons change.
#[derive(Default)]
pub(super) struct PaletteWrites {
    dirty: Vec<bool>,
    window: Range<usize>,
}

impl PaletteWrites {
    pub fn stage(&mut self, mirror: &mut [u8], stride: usize, slot: usize, bytes: &[u8]) {
        let offset = slot * stride;
        let dst = &mut mirror[offset..offset + bytes.len()];
        if dst == bytes {
            return;
        }
        dst.copy_from_slice(bytes);
        if self.dirty.len() <= slot {
            self.dirty.resize(slot + 1, false);
        }
        self.dirty[slot] = true;
        self.window = if self.window.is_empty() {
            slot..slot + 1
        } else {
            self.window.start.min(slot)..self.window.end.max(slot + 1)
        };
    }

    // The newly allocated GPU buffer is initialized from the complete mirror.
    pub fn reset(&mut self) {
        self.dirty.clear();
        self.window = 0..0;
    }

    pub fn flush(&mut self, stride: usize, size: usize, mut write: impl FnMut(Range<usize>)) {
        let mut run: Option<Range<usize>> = None;
        for i in std::mem::take(&mut self.window) {
            if !std::mem::take(&mut self.dirty[i]) {
                continue;
            }
            // Merge small holes but bound the cost of bridging sparse updates.
            if let Some(span) = &mut run {
                if i * stride <= span.end + 2 * stride {
                    span.end = i * stride + size;
                    continue;
                }
            }
            let start = i * stride;
            if let Some(span) = run.replace(start..start + size) {
                write(span);
            }
        }
        if let Some(span) = run {
            write(span);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_actor_indices_require_full_draw_index_range() {
        use wgpu::DownlevelFlags as Flags;
        let complete =
            Flags::COMPUTE_SHADERS | Flags::INDIRECT_EXECUTION | Flags::FULL_DRAW_INDEX_UINT32;
        assert!(supports_coverage(complete));
        for feature in [
            Flags::COMPUTE_SHADERS,
            Flags::INDIRECT_EXECUTION,
            Flags::FULL_DRAW_INDEX_UINT32,
        ] {
            assert!(!supports_coverage(complete - feature));
        }
    }

    #[test]
    fn retry_only_one_timeout() {
        use wgpu::SurfaceError::{Lost, OutOfMemory, Outdated, Timeout};
        for (first, expected, calls) in [
            (Ok(7), Ok(7), 1),
            (Err(Timeout), Ok(9), 2),
            (Err(Outdated), Err(Outdated), 1),
            (Err(Lost), Err(Lost), 1),
            (Err(OutOfMemory), Err(OutOfMemory), 1),
        ] {
            let mut count = 0;
            let actual = acquire(|| {
                count += 1;
                if count == 1 {
                    first.clone()
                } else {
                    Ok(9)
                }
            });
            assert_eq!((actual, count), (expected, calls));
        }
        let mut count = 0;
        let result = acquire::<()>(|| {
            count += 1;
            Err(Timeout)
        });
        assert_eq!((result, count), (Err(Timeout), 2));
    }

    #[test]
    fn only_android_vulkan_uses_split_submission() {
        assert_eq!(enabled(BackendKind::Vulkan), cfg!(target_os = "android"));
        for backend in [
            BackendKind::Metal,
            BackendKind::WebGpu,
            BackendKind::WebGl2,
            BackendKind::Other,
            BackendKind::Dx12,
        ] {
            assert!(!enabled(backend));
        }
    }

    #[test]
    fn unordered_palettes_merge_and_keep_the_latest_bytes() {
        let mut dirty = PaletteWrites::default();
        let mut mirror = vec![0; 43 * 4096];
        for slot in (1..=42).rev() {
            dirty.stage(&mut mirror, 4096, slot, &[slot as u8; 4096]);
        }
        dirty.stage(&mut mirror, 4096, 2, &[77; 4096]);
        let mut writes = Vec::new();
        dirty.flush(4096, 4096, |r| writes.push(r));
        assert_eq!(writes, vec![4096..43 * 4096]);
        assert_eq!(mirror[2 * 4096], 77);
        dirty.stage(&mut mirror, 4096, 2, &[77; 4096]);
        dirty.flush(4096, 4096, |_| panic!("redundant upload"));
    }

    #[test]
    fn gpu_instance_uploads_survive_shrink_regrowth_and_recycling() {
        use crate::{RenderConfig, WgpuContext};
        use wgpu::BufferUsages as Usage;

        let Ok(ctx) = pollster::block_on(WgpuContext::initialize(&RenderConfig::default(), None))
        else {
            assert!(std::env::var_os("OGRE_REQUIRE_GPU_TESTS").is_none());
            return;
        };
        let buffer = |usage| {
            ctx.device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: 128 * 1024,
                usage,
                mapped_at_creation: false,
            })
        };
        let mut frame = VulkanFrame::new();
        let dst = buffer(Usage::COPY_DST | Usage::COPY_SRC);
        let read = buffer(Usage::COPY_DST | Usage::MAP_READ);
        for (value, len) in [
            (3u8, 224),
            (3, 224),
            (7, 112),
            (3, 224),
            (8, 80 * 1024),
            (3, 224),
        ] {
            let expected = vec![value; len];
            let mut scene = ctx.device.create_command_encoder(&Default::default());
            frame.upload_instances(&ctx.device, &mut scene, &dst, &expected);
            assert!(frame.instances.len() <= 64 * 1024);
            frame.belt.finish();
            ctx.queue.submit([scene.finish()]);
            frame.belt.recall();

            // Read from a subsequent submission, like the compositor.
            let mut post = ctx.device.create_command_encoder(&Default::default());
            post.copy_buffer_to_buffer(&dst, 0, &read, 0, len as u64);
            ctx.queue.submit([post.finish()]);
            let slice = read.slice(0..len as u64);
            slice.map_async(wgpu::MapMode::Read, |result| result.unwrap());
            let _ = ctx.device.poll(wgpu::Maintain::Wait);
            assert_eq!(&*slice.get_mapped_range(), expected.as_slice());
            read.unmap();
        }
    }

    #[test]
    fn sparse_slots_keep_padding_and_growth_clears_pending_writes() {
        let mut dirty = PaletteWrites::default();
        let mut mirror = vec![9; 128 * 16];
        for i in [127, 1, 3] {
            dirty.stage(&mut mirror, 16, i, &[5; 8]);
        }
        let mut spans = Vec::new();
        dirty.flush(16, 8, |r| spans.push(r));
        assert_eq!(spans, vec![16..56, 2032..2040]);
        assert_eq!(mirror[24..48], [9; 24]);
        dirty.stage(&mut mirror, 16, 7, &[3; 8]);
        dirty.reset();
        dirty.flush(16, 8, |_| panic!("buffer was initialized from mirror"));
        assert_eq!(mirror[112..120], [3; 8]);
    }

    #[test]
    fn queue_policy_only_combines_adaptive_offscreen_work() {
        for offscreen in [true, false] {
            assert_eq!(super::single_submit(Some("adaptive"), offscreen), offscreen);
            assert!(super::single_submit(Some("1"), offscreen));
            assert!(!super::single_submit(Some("overlap"), offscreen));
            assert!(!super::single_submit(None, offscreen));
        }
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn capture_copies_every_row_and_reuses_the_snapshot() {
        use crate::{RenderConfig, WgpuContext};
        let Ok(ctx) = pollster::block_on(WgpuContext::initialize(&RenderConfig::default(), None))
        else {
            assert!(std::env::var_os("OGRE_REQUIRE_GPU_TESTS").is_none());
            return;
        };
        let size = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: wgpu::TextureFormat::Rgba8Unorm,
            width: 64,
            height: 3,
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: wgpu::CompositeAlphaMode::Auto,
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };
        let copy = Capture::new(&ctx.device, &size);
        let read = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 3 * 256,
            mapped_at_creation: false,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        });
        for (color, expected) in [
            (wgpu::Color::RED, [255, 0, 0, 255]),
            (wgpu::Color::GREEN, [0, 255, 0, 255]),
        ] {
            let mut encoder = ctx.device.create_command_encoder(&Default::default());
            drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &copy.view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(color),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            }));
            copy.copy(&mut encoder);
            encoder.copy_texture_to_buffer(
                copy.snapshot.as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: &read,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(256),
                        rows_per_image: Some(3),
                    },
                },
                copy.snapshot.size(),
            );
            ctx.queue.submit([encoder.finish()]);
            read.slice(..)
                .map_async(wgpu::MapMode::Read, |r| r.unwrap());
            ctx.device.poll(wgpu::Maintain::Wait);
            assert!(read
                .slice(..)
                .get_mapped_range()
                .chunks_exact(4)
                .all(|p| p == expected));
            read.unmap();
        }
    }
}
