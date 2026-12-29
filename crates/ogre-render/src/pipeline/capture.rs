//! Render the same composite to an offscreen texture while skipping acquisition.
// A rolling limit keeps the GPU busy while bounding the lifetime of
// unpresented frames. Waiting for every Nth frame would empty the queue.
#[cfg(not(target_arch = "wasm32"))]
struct Window<T> {
    limit: usize,
    submissions: std::collections::VecDeque<T>,
}

#[cfg(not(target_arch = "wasm32"))]
impl<T> Window<T> {
    fn new() -> Self {
        Self {
            limit: 0,
            submissions: Default::default(),
        }
    }

    fn configure(&mut self, limit: usize) -> bool {
        if limit > 64 {
            return false;
        }
        self.limit = limit;
        if limit == 0 {
            self.submissions.clear();
        }
        true
    }

    fn submit(&mut self, mut wait: impl FnMut(T), submit: impl FnOnce() -> T) {
        if self.limit == 0 {
            submit();
            return;
        }
        while self.submissions.len() >= self.limit {
            wait(self.submissions.pop_front().expect("positive queue length"));
        }
        self.submissions.push_back(submit());
    }
}

pub(super) struct Capture {
    target: Option<wgpu::Texture>,
    pub view: wgpu::TextureView,
    pub snapshot: wgpu::Texture,
    initialized: std::sync::atomic::AtomicBool,
    #[cfg(not(target_arch = "wasm32"))]
    window: Window<wgpu::SubmissionIndex>,
}

impl Capture {
    pub fn new(device: &wgpu::Device, config: &wgpu::SurfaceConfiguration, direct: bool) -> Self {
        let texture = |usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some("OgreWM offscreen frame"),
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
        use wgpu::TextureUsages as Usage;
        let target = (!direct).then(|| texture(Usage::RENDER_ATTACHMENT | Usage::COPY_SRC));
        let mut usage = Usage::COPY_DST | Usage::COPY_SRC | Usage::TEXTURE_BINDING;
        if direct {
            usage |= Usage::RENDER_ATTACHMENT;
        }
        let snapshot = texture(usage);
        let view = target
            .as_ref()
            .unwrap_or(&snapshot)
            .create_view(&Default::default());
        Self {
            target,
            view,
            snapshot,
            initialized: false.into(),
            #[cfg(not(target_arch = "wasm32"))]
            window: Window::new(),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn submit(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame: wgpu::CommandBuffer,
    ) {
        self.window.submit(
            |oldest| {
                device.poll(wgpu::Maintain::WaitForSubmissionIndex(oldest));
            },
            || queue.submit([frame]),
        );
    }

    pub fn direct(&self) -> bool {
        self.target.is_none()
    }

    pub fn finish(&self, encoder: &mut wgpu::CommandEncoder) {
        if let Some(target) = &self.target {
            encoder.copy_texture_to_texture(
                target.as_image_copy(),
                self.snapshot.as_image_copy(),
                target.size(),
            );
        }
        self.initialized
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn read_rgba(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
    ) -> Result<crate::OffscreenFrame, crate::RenderError> {
        use crate::RenderError::SurfaceError;
        use wgpu::TextureFormat::*;
        if !self.initialized.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(SurfaceError(
                "Render a frame after enabling or resizing capture".into(),
            ));
        }
        let bgra = match self.snapshot.format() {
            Rgba8Unorm | Rgba8UnormSrgb => false,
            Bgra8Unorm | Bgra8UnormSrgb => true,
            _ => return Err(SurfaceError("Capture requires RGBA8 or BGRA8".into())),
        };
        let width = self.snapshot.width();
        let height = self.snapshot.height();
        let row_bytes = u64::from(width) * 4;
        let pitch = super::align_up(row_bytes, u64::from(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT));
        let size = pitch
            .checked_mul(u64::from(height))
            .filter(|size| {
                *size <= device.limits().max_buffer_size
                    && *size <= isize::MAX as u64
                    && pitch <= u32::MAX as u64
            })
            .ok_or_else(|| SurfaceError("Frame exceeds readback limits".into()))?;
        let read = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("OgreWM native frame readback"),
            size,
            mapped_at_creation: false,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            self.snapshot.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &read,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(pitch as u32),
                    rows_per_image: None,
                },
            },
            self.snapshot.size(),
        );
        queue.submit([encoder.finish()]);
        let slice = read.slice(..);
        let (sender, receiver) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        device.poll(wgpu::Maintain::Wait);
        receiver
            .try_recv()
            .map_err(|e| SurfaceError(format!("Capture callback failed: {e}")))?
            .map_err(|e| SurfaceError(format!("Capture mapping failed: {e}")))?;
        let mapped = slice.get_mapped_range();
        let mut rgba = Vec::with_capacity((row_bytes * u64::from(height)) as usize);
        for bytes in mapped.chunks_exact(pitch as usize) {
            rgba.extend_from_slice(&bytes[..row_bytes as usize]);
        }
        drop(mapped);
        read.unmap();
        if bgra {
            for pixel in rgba.chunks_exact_mut(4) {
                pixel.swap(0, 2);
            }
        }
        Ok(crate::OffscreenFrame {
            width,
            height,
            rgba,
        })
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl super::PbrRenderer {
    /// Bound outstanding offscreen composite submissions for this capture
    /// target. Zero (default) leaves scheduling to the driver. For limits
    /// 1..=64, wait for the oldest tracked submission before adding another
    /// when the window is full. This can block the render thread.
    ///
    /// Configure after enabling capture and before rendering. Work submitted
    /// before enabling the limit is untracked. Resizing, disabling capture,
    /// or switching between copy and direct targets resets the limit.
    /// Returns false with no change on an invalid limit or missing target.
    pub fn set_capture_latency(&mut self, max_frames: usize) -> bool {
        self.capture
            .as_mut()
            .is_some_and(|c| c.window.configure(max_frames))
    }

    /// Read the latest offscreen composite as tightly packed RGBA8 in row order.
    /// Preserves encoded channel values without colour-space conversion. This
    /// blocks for GPU completion, so use only outside timed frame sequences.
    pub fn read_captured_rgba(&self) -> Result<crate::OffscreenFrame, crate::RenderError> {
        self.capture
            .as_ref()
            .ok_or_else(|| {
                crate::RenderError::SurfaceError("Offscreen capture is disabled".into())
            })?
            .read_rgba(&self.device, &self.queue)
    }
}

#[cfg(test)]
mod tests {
    use super::Capture;
    use crate::{shadow_cache, BackendKind, RenderConfig, WgpuContext};

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn capture_limits_slide_without_waiting_for_newer_frames() {
        let mut window = super::Window::new();
        let mut waits = Vec::new();
        window.submit(|_| panic!("unlimited"), || 0);
        assert!(window.configure(3));
        for i in 1..=7 {
            window.submit(|old| waits.push(old), || i);
        }
        assert_eq!(waits, [1, 2, 3, 4]);
        assert_eq!(window.submissions, [5, 6, 7]);
        assert!(!window.configure(65));
        assert_eq!(window.limit, 3);
        assert!(window.configure(1));
        window.submit(|old| waits.push(old), || 8);
        assert_eq!(waits, [1, 2, 3, 4, 5, 6, 7]);
        assert_eq!(window.submissions, [8]);
        assert!(window.configure(0));
        window.submit(|_| panic!("unlimited"), || 9);
        assert!(window.submissions.is_empty());
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn native_readback_removes_alignment_and_converts_bgra() {
        let Ok(ctx) = pollster::block_on(WgpuContext::initialize(&RenderConfig::default(), None))
        else {
            assert!(std::env::var_os("OGRE_REQUIRE_GPU_TESTS").is_none());
            return;
        };
        use wgpu::TextureFormat::*;
        for (format, width) in [
            (Rgba8Unorm, 63),
            (Rgba8UnormSrgb, 65),
            (Bgra8Unorm, 63),
            (Bgra8UnormSrgb, 65),
        ] {
            let size = wgpu::SurfaceConfiguration {
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                format,
                width,
                height: 3,
                present_mode: wgpu::PresentMode::Fifo,
                alpha_mode: wgpu::CompositeAlphaMode::Auto,
                view_formats: vec![],
                desired_maximum_frame_latency: 2,
            };
            let copy = Capture::new(&ctx.device, &size, false);
            assert!(copy.read_rgba(&ctx.device, &ctx.queue).is_err());
            let mut encoder = ctx.device.create_command_encoder(&Default::default());
            copy.finish(&mut encoder);
            ctx.queue.submit([encoder.finish()]);
            let bytes: Vec<u8> = (0..width * 3)
                .flat_map(|i| [i as u8, 71, 232, 199])
                .collect();
            ctx.queue.write_texture(
                copy.snapshot.as_image_copy(),
                &bytes,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(width * 4),
                    rows_per_image: None,
                },
                copy.snapshot.size(),
            );
            let frame = copy.read_rgba(&ctx.device, &ctx.queue).unwrap();
            assert_eq!((frame.width, frame.height), (width, 3));
            assert_eq!(frame.rgba.len(), bytes.len());
            for (i, pixel) in frame.rgba.chunks_exact(4).enumerate() {
                let expected = if matches!(format, Bgra8Unorm | Bgra8UnormSrgb) {
                    [232, 71, i as u8, 199]
                } else {
                    [i as u8, 71, 232, 199]
                };
                assert_eq!(pixel, expected);
            }
        }
    }

    #[test]
    fn metal_poses_use_the_shared_storage_path() {
        assert_eq!(
            shadow_cache::palette_usage(BackendKind::Metal),
            wgpu::BufferUsages::STORAGE
        );
        assert!(shadow_cache::palette_usage(BackendKind::WebGl2).is_empty());
    }

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn capture_copies_every_row_and_reuses_the_snapshot() {
        let Ok(ctx) = pollster::block_on(WgpuContext::initialize(&RenderConfig::default(), None))
        else {
            assert!(std::env::var_os("OGRE_REQUIRE_GPU_TESTS").is_none());
            return;
        };
        for (format, red) in [
            (wgpu::TextureFormat::Rgba8Unorm, [255, 0, 0, 255]),
            (wgpu::TextureFormat::Bgra8UnormSrgb, [0, 0, 255, 255]),
        ] {
            let size = wgpu::SurfaceConfiguration {
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                format,
                width: 64,
                height: 3,
                present_mode: wgpu::PresentMode::Fifo,
                alpha_mode: wgpu::CompositeAlphaMode::Auto,
                view_formats: vec![],
                desired_maximum_frame_latency: 2,
            };
            for direct in [false, true] {
                let mut copy = Capture::new(&ctx.device, &size, direct);
                assert!(copy.window.configure(1));
                assert_eq!(copy.direct(), direct);
                assert_eq!(
                    copy.snapshot
                        .usage()
                        .contains(wgpu::TextureUsages::RENDER_ATTACHMENT),
                    direct
                );
                let read = ctx.device.create_buffer(&wgpu::BufferDescriptor {
                    label: None,
                    size: 3 * 256,
                    mapped_at_creation: false,
                    usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                });
                for (color, expected) in [
                    (wgpu::Color::RED, red),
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
                    copy.finish(&mut encoder);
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
                    // The second submission reaps a previously completed
                    // index. Both target types keep the exact pixels.
                    copy.submit(&ctx.device, &ctx.queue, encoder.finish());
                    assert_eq!(copy.window.submissions.len(), 1);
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
    }
}
