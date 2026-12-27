mod animated;
mod graph;
use graph::{Pass, Resource};
#[cfg(any(target_os = "android", all(test, not(target_arch = "wasm32"))))]
mod pacing;
#[cfg(any(target_os = "android", all(test, not(target_arch = "wasm32"))))]
mod scheduler;
mod vulkan;
use crate::backend::{BackendKind, RenderConfig};
#[cfg(any(target_os = "android", all(test, not(target_arch = "wasm32"))))]
mod coverage;
use crate::compositor::CompositorConfig;
use crate::debug_draw::{DebugDrawFlags, DebugLineBatch, DebugVertex};
use crate::error::RenderError;
use crate::gpu_timer::{GpuTimer, GpuTimings, RenderStage};
use crate::ibl::{parse_radiance_hdr, GpuIblResources};
use crate::renderer::{
    FrameRenderStats, InstanceData, InstancedBatch, BLOOM_WGSL_SOURCE, DEBUG_WGSL_SOURCE,
    PBR_WGSL_SOURCE, POSTPROCESS_WGSL_SOURCE, SHADOW_WGSL_SOURCE, SKYBOX_WGSL_SOURCE,
};
use crate::shadow_cache::{self, ShadowCache};
use crate::uniforms::{
    compute_csm_light_vps, compute_spot_light_vp, primary_spot_light_slot, BloomUniform,
    CameraUniform, CompositorUniform, LightArrayUniform, MaterialUniform, ShadowCascadeUniform,
    SkinUniform, SHADOW_ATLAS_HEIGHT, SHADOW_ATLAS_TILES, SHADOW_ATLAS_WIDTH, SHADOW_CASCADE_COUNT,
    SHADOW_TILE_SIZE,
};
use ogre_assets::{AlphaMode, MeshData, PbrMaterial, TextureData, TextureFormat, Vertex};
use ogre_core::{Camera, Mat4, SceneManager};
use std::collections::{HashMap, HashSet};
use std::mem::{size_of, size_of_val};
use std::num::NonZeroU64;
use wgpu::util::DeviceExt;

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth24Plus;
const SHADOW_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const INITIAL_BATCH_CAPACITY: usize = 64;
const INITIAL_INSTANCE_CAPACITY: usize = 256;
const INITIAL_SKIN_CAPACITY: usize = 8;

/// Live GPU memory residency telemetry for resource lifecycle auditing & GC.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GpuResourceStats {
    pub mesh_count: usize,
    pub texture_count: usize,
    pub material_bind_group_count: usize,
}

type MaterialTextureKey = (Option<u32>, Option<u32>, Option<u32>, Option<u32>);

/// Bits follow the four texture bindings in pbr.wgsl. Only skip samples whose
/// result is known exactly. The default XY normal is 128/255, so even a missing
/// normal texture can perturb the surface when the scale is nonzero.
fn material_fallback_mask(mat: &PbrMaterial) -> f32 {
    let white_albedo = mat.base_color_texture.is_none();
    let flat_normal = mat.normal_texture.is_none() && mat.normal_scale == 0.0;
    let white_orm = mat.metallic_roughness_texture.is_none() && mat.occlusion_texture.is_none();
    let white_emissive = mat.emissive_texture.is_none();
    let shared_emissive = !white_albedo
        && mat.emissive_texture == mat.base_color_texture
        && mat.emissive_uv_transform == mat.base_color_uv_transform;
    let default_normal = mat.normal_texture.is_none() && !flat_normal;
    (u8::from(white_albedo)
        | (u8::from(flat_normal) << 1)
        | (u8::from(white_orm) << 2)
        | (u8::from(white_emissive) << 3)
        | (u8::from(shared_emissive) << 4)
        | (u8::from(default_normal) << 5)) as f32
}

/// Retain allocation capacity across frames. Batch order and uniform offsets are
/// independent: any number of draws can point at the same aligned material slot.
#[derive(Default)]
struct MaterialFrame {
    default_mat: PbrMaterial,
    slots: HashMap<usize, usize>,
    batch_slot: Vec<usize>,
    keys: Vec<MaterialTextureKey>,
    uniforms: Vec<u8>,
    opaque: Vec<usize>,
    double_sided: Vec<usize>,
    transparent: Vec<(usize, f32)>,
}

impl MaterialFrame {
    /// Return one coalesced range, empty if the resident bytes already match.
    /// Re-evaluate each visible material so edits to existing IDs take effect.
    fn prepare(
        &mut self,
        batches: &[InstancedBatch],
        materials: &[PbrMaterial],
        instances: &[InstanceData],
        camera: ogre_core::Vec3,
        stride: usize,
    ) -> std::ops::Range<usize> {
        self.slots.clear();
        self.batch_slot.clear();
        self.keys.clear();
        self.opaque.clear();
        self.double_sided.clear();
        self.transparent.clear();

        let mut first = usize::MAX;
        let mut end = 0;
        for (index, batch) in batches.iter().enumerate() {
            // Out-of-range material handles all resolve to the same default.
            let id = (batch.material_id.0 as usize).min(materials.len());
            let mat = materials.get(id).unwrap_or(&self.default_mat);
            let slot = *self.slots.entry(id).or_insert(self.keys.len());
            self.batch_slot.push(slot);
            if slot == self.keys.len() {
                self.keys.push((
                    mat.base_color_texture,
                    mat.normal_texture,
                    mat.metallic_roughness_texture.or(mat.occlusion_texture),
                    mat.emissive_texture,
                ));
                let mut data = MaterialUniform::from_pbr(mat);
                // Only bits 0..5 describe textures. Keep the region flag in bit 6.
                data.clearcoat_params[3] += material_fallback_mask(mat);
                let bytes = bytemuck::bytes_of(&data);
                let start = slot * stride;
                let stop = start + bytes.len();
                if self.uniforms.get(start..stop) != Some(bytes) {
                    if self.uniforms.len() < stop {
                        self.uniforms.resize(stop, 0);
                    }
                    self.uniforms[start..stop].copy_from_slice(bytes);
                    first = first.min(start);
                    end = stop;
                }
            }

            if matches!(mat.alpha_mode, AlphaMode::Blend) {
                let pos = instances
                    .get(batch.first_instance as usize)
                    .map_or(ogre_core::Vec3::ZERO, |inst| {
                        ogre_core::Vec3::from_slice(&inst.model_col3)
                    });
                self.transparent.push((index, camera.distance_squared(pos)));
            } else if mat.double_sided {
                self.double_sided.push(index);
            } else {
                self.opaque.push(index);
            }
        }
        self.transparent
            .sort_unstable_by(|a, b| b.1.total_cmp(&a.1));
        first.min(end)..end
    }
}

/// Rounds `value` up to the nearest multiple of `alignment`.
pub const fn align_up(value: u64, alignment: u64) -> u64 {
    if alignment == 0 {
        return value;
    }
    value.div_ceil(alignment) * alignment
}

/// Packs a unit 3D tangent + handedness (`+1` or `-1`) into a single normal finite `f32`
/// using 13-bit octahedral encoding (`< 0.02°` error). Returns `0.0` for degenerate inputs.
pub(crate) fn pack_tangent_f32(tangent: [f32; 4]) -> f32 {
    let mut x = tangent[0];
    let mut y = tangent[1];
    let mut z = tangent[2];
    let l1 = x.abs() + y.abs() + z.abs();
    if !l1.is_finite() || l1 < 1e-6 {
        return 0.0;
    }
    x /= l1;
    y /= l1;
    z /= l1;
    if z < 0.0 {
        let ox = (1.0 - y.abs()) * if x >= 0.0 { 1.0 } else { -1.0 };
        let oy = (1.0 - x.abs()) * if y >= 0.0 { 1.0 } else { -1.0 };
        x = ox;
        y = oy;
    }
    let qx = ((x * 0.5 + 0.5).clamp(0.0, 1.0) * 8191.0).round() as u32;
    let qy = ((y * 0.5 + 0.5).clamp(0.0, 1.0) * 8191.0).round() as u32;
    let sign_bit = if tangent[3] < 0.0 { 0u32 } else { 1u32 << 26 };
    // Exponent bits sit in 0x40..=0x4F (always normal positive finite IEEE-754 float).
    let bits = 0x2000_0000u32 | sign_bit | (qy << 13) | qx;
    f32::from_bits(bits)
}

/// Rendering layout. The public asset Vertex remains 56 bytes for existing importers.
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct StreamVertex {
    pub vertex: Vertex,
    pub color: [f32; 3],
    /// Octahedral-packed explicit glTF tangent + handedness (`0.0` = derivative TBN).
    pub tangent_packed: f32,
    /// Three per-vertex sparse deltas. XYZ are full precision position bits.
    /// W carries three signed 1/256 normal changes and the 1-based weight slot.
    pub displacements: [[u32; 4]; 3],
}

impl From<Vertex> for StreamVertex {
    fn from(vertex: Vertex) -> Self {
        Self {
            vertex,
            color: [1.; 3],
            tangent_packed: 0.0,
            displacements: [[0; 4]; 3],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct StreamInstance {
    pub transform: InstanceData,
    pub blend: [f32; 12],
}

pub(crate) fn stream_layouts() -> (
    wgpu::VertexBufferLayout<'static>,
    wgpu::VertexBufferLayout<'static>,
) {
    const VERTEX: [wgpu::VertexAttribute; 9] = wgpu::vertex_attr_array![
        0=>Float32x3, 1=>Float32x3, 2=>Float32x2, 3=>Uint16x4,
        4=>Float32x4, 9=>Float32x4, 10=>Uint32x4, 11=>Uint32x4, 15=>Uint32x4
    ];
    const INSTANCE: [wgpu::VertexAttribute; 7] = wgpu::vertex_attr_array![
        5=>Float32x4, 6=>Float32x4, 7=>Float32x4, 8=>Float32x4, 12=>Float32x4, 13=>Float32x4, 14=>Float32x4
    ];
    (
        wgpu::VertexBufferLayout {
            array_stride: size_of::<StreamVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &VERTEX,
        },
        wgpu::VertexBufferLayout {
            array_stride: size_of::<StreamInstance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &INSTANCE,
        },
    )
}

/// Uploaded GPU vertex and index buffers for a single [`MeshData`].
pub struct GpuMesh {
    pub vertex_buffer: wgpu::Buffer,
    pub index_buffer: wgpu::Buffer,
    pub index_count: u32,
}

impl GpuMesh {
    pub fn from_mesh_data(device: &wgpu::Device, mesh: &MeshData) -> Self {
        let vertices: Vec<_> = mesh
            .vertices
            .iter()
            .enumerate()
            .map(|(i, &v)| {
                let mut sv = StreamVertex::from(v);
                if let Some(&t) = mesh.tangents.get(i) {
                    sv.tangent_packed = pack_tangent_f32(t);
                }
                sv
            })
            .collect();
        Self::from_stream(device, &vertices, &mesh.indices, false)
    }

    fn from_stream(
        device: &wgpu::Device,
        vertices: &[StreamVertex],
        indices: &[u32],
        cache: bool,
    ) -> Self {
        let mut usage = wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST;
        if cache && shadow_cache::eligible(vertices) {
            usage |= wgpu::BufferUsages::STORAGE;
        }
        let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("OgreWM VertexBuffer"),
            contents: bytemuck::cast_slice(vertices),
            usage,
        });

        let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("OgreWM IndexBuffer"),
            contents: bytemuck::cast_slice(indices),
            usage: wgpu::BufferUsages::INDEX
                | wgpu::BufferUsages::COPY_DST
                | if vulkan::coverage_enabled() {
                    usage & wgpu::BufferUsages::STORAGE
                } else {
                    wgpu::BufferUsages::empty()
                },
        });

        Self {
            vertex_buffer,
            index_buffer,
            index_count: indices.len() as u32,
        }
    }
}

/// Box-filter one RGBA8 mip in linear light. Amortize sRGB conversion over all
/// uploads with 14-bit intermediate precision. Alpha and data maps stay linear.
fn mip_rgba8(src: &[u8], w: usize, h: usize, srgb: bool) -> Vec<u8> {
    static TABLES: std::sync::LazyLock<([u32; 256], [u8; 16384])> =
        std::sync::LazyLock::new(|| {
            let decode = std::array::from_fn(|i| {
                let c = i as f32 / 255.;
                let v = if c <= 0.04045 {
                    c / 12.92
                } else {
                    ((c + 0.055) / 1.055).powf(2.4)
                };
                (v * 16383.).round() as u32
            });
            let encode = std::array::from_fn(|i| {
                let v = i as f32 / 16383.;
                let c = if v <= 0.0031308 {
                    12.92 * v
                } else {
                    1.055 * v.powf(1. / 2.4) - 0.055
                };
                (c * 255.).round() as u8
            });
            (decode, encode)
        });
    let (decode, encode) = &*TABLES;
    let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
    let mut dst = Vec::with_capacity(nw * nh * 4);
    for y in 0..nh {
        // Fold any unpaired edge into the last box on odd-sized images.
        let bottom = if y + 1 == nh { h } else { y * 2 + 2 };
        for x in 0..nw {
            let right = if x + 1 == nw { w } else { x * 2 + 2 };
            let n = ((bottom - y * 2) * (right - x * 2)) as u32;
            let mut sum = [0u32; 4];
            for row in y * 2..bottom {
                let pixels = &src[(row * w + x * 2) * 4..(row * w + right) * 4];
                for pix in pixels.chunks_exact(4) {
                    for c in 0..3 {
                        sum[c] += if srgb {
                            decode[pix[c] as usize]
                        } else {
                            pix[c] as u32
                        };
                    }
                    sum[3] += pix[3] as u32;
                }
            }
            let [r, g, b, a] = sum.map(|v| (v + n / 2) / n);
            let rgb = [r, g, b].map(|v| if srgb { encode[v as usize] } else { v as u8 });
            dst.extend_from_slice(&rgb);
            dst.push(a as u8);
        }
    }
    dst
}

/// Uploaded GPU 2D texture and view.
pub struct GpuTexture {
    pub _texture: wgpu::Texture,
    pub view: wgpu::TextureView,
}

impl GpuTexture {
    /// Resolves a KTX2 Vulkan format code to a native compressed `wgpu::TextureFormat` if supported.
    fn resolve_ktx2_format(
        vk_format: u32,
        supercompression: u32,
        features: wgpu::Features,
    ) -> Option<(wgpu::TextureFormat, u32)> {
        if supercompression != 0 {
            return None;
        }
        match vk_format {
            // VK_FORMAT_BC7_UNORM_BLOCK / SRGB_BLOCK (16 bytes per 4x4 block)
            145 if features.contains(wgpu::Features::TEXTURE_COMPRESSION_BC) => {
                Some((wgpu::TextureFormat::Bc7RgbaUnorm, 16))
            }
            146 if features.contains(wgpu::Features::TEXTURE_COMPRESSION_BC) => {
                Some((wgpu::TextureFormat::Bc7RgbaUnormSrgb, 16))
            }
            // VK_FORMAT_ETC2_R8G8B8A8_UNORM_BLOCK / SRGB_BLOCK (16 bytes per 4x4 block)
            151 if features.contains(wgpu::Features::TEXTURE_COMPRESSION_ETC2) => {
                Some((wgpu::TextureFormat::Etc2Rgba8Unorm, 16))
            }
            152 if features.contains(wgpu::Features::TEXTURE_COMPRESSION_ETC2) => {
                Some((wgpu::TextureFormat::Etc2Rgba8UnormSrgb, 16))
            }
            // VK_FORMAT_ASTC_4x4_UNORM_BLOCK / SRGB_BLOCK (16 bytes per 4x4 block)
            157 if features.contains(wgpu::Features::TEXTURE_COMPRESSION_ASTC) => Some((
                wgpu::TextureFormat::Astc {
                    block: wgpu::AstcBlock::B4x4,
                    channel: wgpu::AstcChannel::Unorm,
                },
                16,
            )),
            158 if features.contains(wgpu::Features::TEXTURE_COMPRESSION_ASTC) => Some((
                wgpu::TextureFormat::Astc {
                    block: wgpu::AstcBlock::B4x4,
                    channel: wgpu::AstcChannel::UnormSrgb,
                },
                16,
            )),
            _ => None,
        }
    }

    pub fn from_texture_data(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        data: &TextureData,
    ) -> Self {
        let max_dim = device.limits().max_texture_dimension_2d.max(1);
        let width = data.width.max(1);
        let height = data.height.max(1);

        if let TextureFormat::Ktx2Compressed {
            vk_format,
            supercompression,
        } = data.format
        {
            if let Some((compressed_fmt, block_bytes)) =
                Self::resolve_ktx2_format(vk_format, supercompression, device.features())
            {
                let aligned_w = width.div_ceil(4).saturating_mul(4);
                let aligned_h = height.div_ceil(4).saturating_mul(4);
                let blocks_x = aligned_w / 4;
                let blocks_y = aligned_h / 4;
                let expected = (blocks_x as usize)
                    .checked_mul(blocks_y as usize)
                    .and_then(|n| n.checked_mul(block_bytes as usize));
                if aligned_w <= max_dim
                    && aligned_h <= max_dim
                    && matches!(expected, Some(exp) if data.bytes.len() >= exp)
                {
                    let exp = expected.unwrap_or(0);
                    let size = wgpu::Extent3d {
                        width: aligned_w,
                        height: aligned_h,
                        depth_or_array_layers: 1,
                    };
                    let texture = device.create_texture(&wgpu::TextureDescriptor {
                        label: Some(&format!("OgreWM KTX2 Texture {}", data.name)),
                        size,
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: compressed_fmt,
                        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                        view_formats: &[],
                    });
                    queue.write_texture(
                        wgpu::TexelCopyTextureInfo {
                            texture: &texture,
                            mip_level: 0,
                            origin: wgpu::Origin3d::ZERO,
                            aspect: wgpu::TextureAspect::All,
                        },
                        &data.bytes[..exp],
                        wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(blocks_x * block_bytes),
                            rows_per_image: Some(blocks_y),
                        },
                        size,
                    );
                    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
                    return Self {
                        _texture: texture,
                        view,
                    };
                }
            }
            // Unsupported KTX2 hardware compression or malformed block count: upload a safe 1x1 fallback
            // so GPU texture memory is never left uninitialized or populated with compressed noise.
            return Self::create_fallback_1x1(
                device,
                queue,
                &data.name,
                wgpu::TextureFormat::Rgba8Unorm,
            );
        }

        let format = match data.format {
            TextureFormat::Rgba8UnormSrgb => wgpu::TextureFormat::Rgba8UnormSrgb,
            TextureFormat::Rgba8Unorm | TextureFormat::Ktx2Compressed { .. } => {
                wgpu::TextureFormat::Rgba8Unorm
            }
        };

        let expected_bytes = (width as usize)
            .checked_mul(height as usize)
            .and_then(|n| n.checked_mul(4));
        if width > max_dim
            || height > max_dim
            || !matches!(expected_bytes, Some(exp) if data.bytes.len() >= exp)
        {
            return Self::create_fallback_1x1(device, queue, &data.name, format);
        }
        let expected = expected_bytes.unwrap_or(4);

        let size = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };

        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(&format!("OgreWM Texture {}", data.name)),
            size,
            mip_level_count: size.max_mips(wgpu::TextureDimension::D2),
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });

        let mut level = std::borrow::Cow::Borrowed(&data.bytes[..expected]);
        for mip_level in 0..texture.mip_level_count() {
            let extent = size.mip_level_size(mip_level, wgpu::TextureDimension::D2);
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &level,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * extent.width),
                    rows_per_image: Some(extent.height),
                },
                extent,
            );
            if mip_level + 1 < texture.mip_level_count() {
                level = std::borrow::Cow::Owned(mip_rgba8(
                    &level,
                    extent.width as usize,
                    extent.height as usize,
                    format.is_srgb(),
                ));
            }
        }

        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Self {
            _texture: texture,
            view,
        }
    }

    fn create_fallback_1x1(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        name: &str,
        format: wgpu::TextureFormat,
    ) -> Self {
        let size = wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(&format!("OgreWM Fallback Texture {name}")),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &[255u8, 255, 255, 255],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4),
                rows_per_image: Some(1),
            },
            size,
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Self {
            _texture: texture,
            view,
        }
    }
}

/// Real-time `wgpu` Metallic-Roughness PBR renderer featuring:
/// - Directional Shadow Map pass (1024x1024 Depth32Float, 3x3 PCF)
/// - Instanced Cook-Torrance GGX PBR + Multi-Light + Procedural IBL + Texture Mapping
/// - Compositor Post-Process pass (Bloom + FXAA + ACES Filmic Tone Mapping)
pub struct PbrRenderer {
    graph: Option<graph::Plan>,
    #[cfg(target_os = "android")]
    acquisition: Option<pacing::Acquisition<wgpu::SurfaceTexture>>,
    #[cfg(target_os = "android")]
    paced_frames: u32,
    #[cfg(target_os = "android")]
    schedule: scheduler::Scheduler,
    #[cfg(target_os = "android")]
    surface: std::sync::Arc<wgpu::Surface<'static>>,
    #[cfg(not(target_os = "android"))]
    surface: wgpu::Surface<'static>,
    surface_config: wgpu::SurfaceConfiguration,
    device: wgpu::Device,
    queue: wgpu::Queue,
    backend: BackendKind,
    timer: Option<GpuTimer>,
    #[cfg(target_os = "android")]
    subpixel_bits: u32,
    vulkan: Option<Box<vulkan::VulkanFrame>>,
    clear_color: wgpu::Color,
    compositor: CompositorConfig,

    // Offscreen targets & depth buffers
    scene_color_format: wgpu::TextureFormat,
    msaa4_supported: bool,
    active_msaa_samples: u32,
    _scene_color_texture: wgpu::Texture,
    scene_color_view: wgpu::TextureView,
    _scene_msaa_texture: Option<wgpu::Texture>,
    scene_msaa_view: Option<wgpu::TextureView>,
    _depth_texture: wgpu::Texture,
    depth_view: wgpu::TextureView,
    _shadow_texture: wgpu::Texture,
    shadow_view: wgpu::TextureView,

    // Pipelines
    shadow_pipeline: wgpu::RenderPipeline,
    shadow_cache: Option<ShadowCache>,
    animated: Option<animated::Animated>,
    shadow_extent: Option<[f32; 2]>,
    pbr_pipeline: wgpu::RenderPipeline,
    masked_pipelines: [wgpu::RenderPipeline; 2],
    pose_pipelines: Option<[wgpu::RenderPipeline; 2]>,
    pbr_double_sided_pipeline: wgpu::RenderPipeline,
    pbr_transparent_pipeline: wgpu::RenderPipeline,
    skybox_pipeline: wgpu::RenderPipeline,
    debug_pipeline: wgpu::RenderPipeline,
    bloom: KawaseBloom,
    post_pipeline: wgpu::RenderPipeline,

    // Debug line draw overlay
    debug_flags: DebugDrawFlags,
    debug_batch: DebugLineBatch,
    debug_vertex_buffer: wgpu::Buffer,
    debug_vertex_capacity: usize,

    // Frame uniforms & IBL (Group 0)
    camera_buffer: wgpu::Buffer,
    shadow_cascade_buffer: wgpu::Buffer,
    shadow_cascade_stride: u64,
    light_buffer: wgpu::Buffer,
    skin_buffer: wgpu::Buffer,
    skin_stride: u64,
    skin_capacity: usize,
    skin_staging: Vec<u8>,
    last_camera: Option<CameraUniform>,
    last_lights: Option<LightArrayUniform>,
    last_cascades: Vec<u8>,
    ibl: GpuIblResources,
    frame_bind_group_layout: wgpu::BindGroupLayout,
    shadow_bind_group_layout: wgpu::BindGroupLayout,
    shadow_sampler: wgpu::Sampler,
    frame_bind_group: wgpu::BindGroup,
    shadow_bind_group: wgpu::BindGroup,

    // Material uniforms & textures (Group 1)
    material_bind_group_layout: wgpu::BindGroupLayout,
    material_buffer: wgpu::Buffer,
    material_stride: u64,
    material_capacity: usize,
    material_frame: MaterialFrame,
    cascade_staging: Vec<u8>,
    last_post: Option<CompositorUniform>,
    material_sampler: wgpu::Sampler,
    default_white_tex: GpuTexture,
    default_normal_tex: GpuTexture,
    default_orm_tex: GpuTexture,
    gpu_textures: HashMap<u32, GpuTexture>,
    material_bind_group_cache: HashMap<MaterialTextureKey, wgpu::BindGroup>,

    // Instanced vertex buffer
    instance_buffer: wgpu::Buffer,
    stream_instances: Vec<StreamInstance>,
    blend_weights: HashMap<u32, [f32; 12]>,
    instance_capacity: usize,

    // Compositor post-process resources
    post_bind_group_layout: wgpu::BindGroupLayout,
    post_uniform_buffer: wgpu::Buffer,
    post_sampler: wgpu::Sampler,
    post_bind_group: wgpu::BindGroup,

    // Uploaded GPU meshes
    gpu_meshes: HashMap<u32, GpuMesh>,
}

impl PbrRenderer {
    /// Initializes a `PbrRenderer` bound to an HTML `<canvas>` on Web targets.
    ///
    /// On WebGPU, acquires the adapter and logical device BEFORE calling `create_surface(canvas)`
    /// so adapter/device failures never lock the HTMLCanvasElement into WebGPU context mode.
    #[cfg(target_arch = "wasm32")]
    pub async fn from_canvas(
        canvas: web_sys::HtmlCanvasElement,
        config: &RenderConfig,
    ) -> Result<Self, RenderError> {
        use crate::backend::BackendPreference;

        let chosen_backends = match config.preference {
            BackendPreference::Auto => {
                let probe_instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
                    backends: wgpu::Backends::BROWSER_WEBGPU,
                    ..Default::default()
                });
                let has_webgpu_adapter = probe_instance
                    .request_adapter(&wgpu::RequestAdapterOptions {
                        power_preference: wgpu::PowerPreference::HighPerformance,
                        compatible_surface: None,
                        force_fallback_adapter: false,
                    })
                    .await
                    .is_some();

                if has_webgpu_adapter {
                    wgpu::Backends::BROWSER_WEBGPU
                } else {
                    wgpu::Backends::GL
                }
            }
            other => other.to_wgpu_backends(),
        };

        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: chosen_backends,
            ..Default::default()
        });

        if chosen_backends == wgpu::Backends::BROWSER_WEBGPU {
            let (adapter, device, queue, backend) =
                Self::request_adapter_and_device(&instance, None, config)
                    .await
                    .map_err(|err| RenderError::SurfaceError(format!("[pre_surface] {err}")))?;
            let surface = instance
                .create_surface(wgpu::SurfaceTarget::Canvas(canvas))
                .map_err(|err| RenderError::SurfaceError(format!("[post_surface] {err}")))?;
            return Self::from_surface_with_device(
                instance, surface, adapter, device, queue, backend, config,
            )
            .map_err(|err| RenderError::SurfaceError(format!("[post_surface] {err}")));
        }

        let surface = instance
            .create_surface(wgpu::SurfaceTarget::Canvas(canvas))
            .map_err(|err| RenderError::SurfaceError(err.to_string()))?;

        Self::from_surface(instance, surface, config).await
    }

    /// Initializes a `PbrRenderer` bound to a Web Worker `OffscreenCanvas` on Web targets.
    ///
    /// On WebGPU, acquires the adapter and logical device BEFORE calling `create_surface(canvas)`
    /// so adapter/device failures never lock the OffscreenCanvas into WebGPU context mode.
    #[cfg(target_arch = "wasm32")]
    pub async fn from_offscreen_canvas(
        canvas: web_sys::OffscreenCanvas,
        config: &RenderConfig,
    ) -> Result<Self, RenderError> {
        use crate::backend::BackendPreference;

        let chosen_backends = match config.preference {
            BackendPreference::Auto => {
                let probe_instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
                    backends: wgpu::Backends::BROWSER_WEBGPU,
                    ..Default::default()
                });
                let has_webgpu_adapter = probe_instance
                    .request_adapter(&wgpu::RequestAdapterOptions {
                        power_preference: wgpu::PowerPreference::HighPerformance,
                        compatible_surface: None,
                        force_fallback_adapter: false,
                    })
                    .await
                    .is_some();

                if has_webgpu_adapter {
                    wgpu::Backends::BROWSER_WEBGPU
                } else {
                    wgpu::Backends::GL
                }
            }
            other => other.to_wgpu_backends(),
        };

        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: chosen_backends,
            ..Default::default()
        });

        if chosen_backends == wgpu::Backends::BROWSER_WEBGPU {
            let (adapter, device, queue, backend) =
                Self::request_adapter_and_device(&instance, None, config)
                    .await
                    .map_err(|err| RenderError::SurfaceError(format!("[pre_surface] {err}")))?;
            let surface = instance
                .create_surface(wgpu::SurfaceTarget::OffscreenCanvas(canvas))
                .map_err(|err| RenderError::SurfaceError(format!("[post_surface] {err}")))?;
            return Self::from_surface_with_device(
                instance, surface, adapter, device, queue, backend, config,
            )
            .map_err(|err| RenderError::SurfaceError(format!("[post_surface] {err}")));
        }

        let surface = instance
            .create_surface(wgpu::SurfaceTarget::OffscreenCanvas(canvas))
            .map_err(|err| RenderError::SurfaceError(err.to_string()))?;

        Self::from_surface(instance, surface, config).await
    }

    async fn request_adapter_and_device(
        instance: &wgpu::Instance,
        compatible_surface: Option<&wgpu::Surface<'static>>,
        config: &RenderConfig,
    ) -> Result<(wgpu::Adapter, wgpu::Device, wgpu::Queue, BackendKind), RenderError> {
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface,
                force_fallback_adapter: false,
            })
            .await
            .ok_or(RenderError::AdapterNotFound)?;

        let backend = BackendKind::from(adapter.get_info().backend);
        let limits = config
            .preference
            .required_limits(backend)
            .using_resolution(adapter.limits());

        // Only enable portable pass timestamps when advertised. No query
        // resources are allocated until the application opts in.
        let timing = if backend == BackendKind::WebGpu || vulkan::enabled(backend) {
            wgpu::Features::TIMESTAMP_QUERY
        } else {
            wgpu::Features::empty()
        };
        let optional_features = (timing
            | wgpu::Features::TEXTURE_COMPRESSION_BC
            | wgpu::Features::TEXTURE_COMPRESSION_ETC2
            | wgpu::Features::TEXTURE_COMPRESSION_ASTC)
            & adapter.features();

        let (device, queue) = adapter
            .request_device(
                &wgpu::DeviceDescriptor {
                    label: Some("OgreWM Device"),
                    required_features: optional_features,
                    required_limits: limits,
                    memory_hints: wgpu::MemoryHints::Performance,
                },
                None,
            )
            .await
            .map_err(|err| RenderError::DeviceRequestFailed(err.to_string()))?;

        Ok((adapter, device, queue, backend))
    }

    /// Initializes a `PbrRenderer` from an existing `wgpu::Instance` and `wgpu::Surface`.
    pub async fn from_surface(
        instance: wgpu::Instance,
        surface: wgpu::Surface<'static>,
        config: &RenderConfig,
    ) -> Result<Self, RenderError> {
        let (adapter, device, queue, backend) =
            Self::request_adapter_and_device(&instance, Some(&surface), config).await?;
        Self::from_surface_with_device(instance, surface, adapter, device, queue, backend, config)
    }

    fn from_surface_with_device(
        _instance: wgpu::Instance,
        surface: wgpu::Surface<'static>,
        adapter: wgpu::Adapter,
        device: wgpu::Device,
        queue: wgpu::Queue,
        backend: BackendKind,
        config: &RenderConfig,
    ) -> Result<Self, RenderError> {
        let surface_caps = surface.get_capabilities(&adapter);
        let surface_format = surface_caps
            .formats
            .iter()
            .copied()
            .find(|fmt| fmt.is_srgb())
            .or_else(|| surface_caps.formats.first().copied())
            .ok_or_else(|| {
                RenderError::SurfaceError("surface reported zero formats".to_string())
            })?;

        let alpha_mode = surface_caps
            .alpha_modes
            .first()
            .copied()
            .unwrap_or(wgpu::CompositeAlphaMode::Auto);

        let width = config.width.max(1);
        let height = config.height.max(1);

        let present_mode = if surface_caps
            .present_modes
            .contains(&wgpu::PresentMode::Fifo)
        {
            wgpu::PresentMode::Fifo
        } else {
            surface_caps
                .present_modes
                .first()
                .copied()
                .unwrap_or(wgpu::PresentMode::Fifo)
        };

        let surface_config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: surface_format,
            width,
            height,
            present_mode,
            alpha_mode,
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&device, &surface_config);

        // Probe Rgba16Float hardware support (renderable + filterable); safely fall back to Rgba8Unorm.
        let hdr_features = adapter.get_texture_format_features(wgpu::TextureFormat::Rgba16Float);
        let hdr_supported = backend != BackendKind::WebGl2
            && hdr_features.allowed_usages.contains(
                wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            )
            && hdr_features
                .flags
                .contains(wgpu::TextureFormatFeatureFlags::FILTERABLE);
        let scene_color_format = if hdr_supported {
            wgpu::TextureFormat::Rgba16Float
        } else {
            wgpu::TextureFormat::Rgba8Unorm
        };
        let msaa4_supported = supports_msaa4(&adapter, backend, scene_color_format);
        let default_compositor = CompositorConfig::default();
        let active_msaa_samples = if default_compositor.msaa_samples >= 4 && msaa4_supported {
            4
        } else {
            1
        };

        let (scene_color_texture, scene_color_view) =
            create_scene_color_texture(&device, width, height, scene_color_format);
        let (_scene_msaa_texture, scene_msaa_view) = if active_msaa_samples > 1 {
            let (tex, view) = create_msaa_color_texture(
                &device,
                width,
                height,
                scene_color_format,
                active_msaa_samples,
            );
            (Some(tex), Some(view))
        } else {
            (None, None)
        };
        let (depth_texture, depth_view) =
            create_depth_texture(&device, width, height, active_msaa_samples);
        let (shadow_texture, shadow_view) = create_shadow_texture(&device);

        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("OgreWM Shadow Comparison Sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Nearest,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });

        let material_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("OgreWM Material Sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let post_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("OgreWM PostProcess Sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        // Default 1x1 fallback textures (white albedo, flat tangent normal, unit ORM).
        let default_white_tex = GpuTexture::from_texture_data(
            &device,
            &queue,
            &TextureData::solid_rgba("DefaultWhite", [255, 255, 255, 255], true),
        );
        let default_normal_tex = GpuTexture::from_texture_data(
            &device,
            &queue,
            &TextureData::solid_rgba("DefaultFlatNormal", [128, 128, 255, 255], false),
        );
        let default_orm_tex = GpuTexture::from_texture_data(
            &device,
            &queue,
            &TextureData::solid_rgba("DefaultOrm", [255, 255, 255, 255], false),
        );

        let camera_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("OgreWM Camera Uniform"),
            size: size_of::<CameraUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let light_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("OgreWM LightArray Uniform"),
            size: size_of::<LightArrayUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let alignment = u64::from(device.limits().min_uniform_buffer_offset_alignment.max(256));
        let skin_stride = align_up(size_of::<SkinUniform>() as u64, alignment);
        let skin_capacity = INITIAL_SKIN_CAPACITY;
        let mut skin_staging = vec![0u8; (skin_stride as usize) * skin_capacity];
        let identity_skin = SkinUniform::identity();
        let id_bytes = bytemuck::bytes_of(&identity_skin);
        for slot in 0..skin_capacity {
            let off = slot * (skin_stride as usize);
            skin_staging[off..off + id_bytes.len()].copy_from_slice(id_bytes);
        }
        let skin_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("OgreWM Dynamic Skin Palette Buffer"),
            contents: &skin_staging,
            usage: wgpu::BufferUsages::UNIFORM
                | wgpu::BufferUsages::COPY_DST
                | if vulkan::enabled(backend) {
                    shadow_cache::palette_usage()
                } else {
                    wgpu::BufferUsages::empty()
                },
        });

        let shadow_cascade_stride = align_up(size_of::<ShadowCascadeUniform>() as u64, alignment);
        let shadow_cascade_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("OgreWM CSM + Spot Shadow Uniforms"),
            size: shadow_cascade_stride * (SHADOW_ATLAS_TILES as u64),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let ibl = GpuIblResources::new(&device, &queue, default_compositor.environment);

        // Shadow pass bind group layout (dynamic cascade uniform + dynamic per-skeleton palette)
        let shadow_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("OgreWM Shadow BindGroupLayout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::VERTEX,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: true,
                            min_binding_size: NonZeroU64::new(
                                size_of::<ShadowCascadeUniform>() as u64
                            ),
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::VERTEX,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: true,
                            min_binding_size: NonZeroU64::new(size_of::<SkinUniform>() as u64),
                        },
                        count: None,
                    },
                ],
            });

        let shadow_bind_group = create_shadow_bind_group(
            &device,
            &shadow_bind_group_layout,
            &shadow_cascade_buffer,
            &skin_buffer,
        );

        // Main PBR Group 0 layout (Camera + Lights + Shadow + Dynamic Skin + Split-Sum IBL)
        let frame_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("OgreWM Frame BindGroupLayout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: NonZeroU64::new(size_of::<CameraUniform>() as u64),
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: NonZeroU64::new(size_of::<LightArrayUniform>() as u64),
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Depth,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 3,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 4,
                        visibility: wgpu::ShaderStages::VERTEX,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: true,
                            min_binding_size: NonZeroU64::new(size_of::<SkinUniform>() as u64),
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 5,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 6,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 7,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                ],
            });

        let frame_bind_group = create_frame_bind_group(
            &device,
            &frame_bind_group_layout,
            &camera_buffer,
            &light_buffer,
            &shadow_view,
            &shadow_sampler,
            &skin_buffer,
            &ibl,
        );

        // Main PBR Group 1 layout (Dynamic MaterialUniform + Albedo + Normal + ORM + Emissive + Sampler)
        let material_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("OgreWM Material BindGroupLayout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: true,
                            min_binding_size: NonZeroU64::new(size_of::<MaterialUniform>() as u64),
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 3,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 4,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 5,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                ],
            });

        let material_stride = align_up(size_of::<MaterialUniform>() as u64, alignment);
        let material_buffer =
            create_material_buffer(&device, material_stride, INITIAL_BATCH_CAPACITY);
        let instance_buffer = create_instance_buffer(&device, INITIAL_INSTANCE_CAPACITY);

        // Shared vertex (with skinning attributes and RGB) + instance buffer layouts
        let (vertex_layout, instance_layout) = stream_layouts();

        // 1. Shadow Pipeline
        let shadow_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("OgreWM Shadow Shader"),
            source: wgpu::ShaderSource::Wgsl(SHADOW_WGSL_SOURCE.into()),
        });
        let shadow_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("OgreWM Shadow PipelineLayout"),
                bind_group_layouts: &[&shadow_bind_group_layout],
                push_constant_ranges: &[],
            });
        let mut shadow_desc = wgpu::RenderPipelineDescriptor {
            label: Some("OgreWM Shadow Pipeline"),
            layout: Some(&shadow_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shadow_shader,
                entry_point: Some("vs_shadow"),
                buffers: &[vertex_layout.clone(), instance_layout.clone()],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: None,
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: Some(wgpu::Face::Front),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: SHADOW_FORMAT,
                depth_write_enabled: true,
                depth_compare: wgpu::CompareFunction::Less,
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState {
                    constant: 2,
                    slope_scale: 2.0,
                    clamp: 0.0,
                },
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        };
        let shadow_pipeline = device.create_render_pipeline(&shadow_desc);
        let position = wgpu::vertex_attr_array![0 => Float32x4];
        let cached_layout = [wgpu::VertexBufferLayout {
            array_stride: 16,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &position,
        }];
        let shadow_cache = if (backend == BackendKind::WebGpu || vulkan::enabled(backend))
            && shadow_cache::supported(&device)
        {
            shadow_desc.label = Some("OgreWM projected shadow pipeline");
            shadow_desc.vertex.entry_point = Some("vs_prepared");
            shadow_desc.vertex.buffers = &cached_layout;
            Some(ShadowCache::new(
                &device,
                &shadow_desc,
                &shadow_bind_group_layout,
                adapter
                    .get_downlevel_capabilities()
                    .flags
                    .contains(wgpu::DownlevelFlags::VERTEX_STORAGE),
            ))
        } else {
            None
        };

        // 2. Main PBR, Skybox & Debug Pipelines (sample-count parameterized for MSAA 1x / 4x)
        let scene_pipelines = create_scene_pipelines(
            &device,
            &frame_bind_group_layout,
            &material_bind_group_layout,
            scene_color_format,
            active_msaa_samples,
            shadow_cache.is_some(),
        );
        let debug_vertex_capacity = 512usize;
        let debug_vertex_buffer = create_debug_vertex_buffer(&device, debug_vertex_capacity);

        // 2d. Multi-Stage Dual Kawase Bloom Pyramid (half-res + quarter-res HDR)
        let bloom = KawaseBloom::new(
            &device,
            &queue,
            width,
            height,
            scene_color_format,
            &scene_color_view,
            &post_sampler,
        );

        // 3. Compositor Post-Process Pipeline
        let post_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("OgreWM PostProcess BindGroupLayout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: NonZeroU64::new(size_of::<CompositorUniform>() as u64),
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 3,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                ],
            });

        let post_uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("OgreWM Compositor Uniform"),
            size: size_of::<CompositorUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let post_bind_group = create_post_bind_group(
            &device,
            &post_bind_group_layout,
            &post_uniform_buffer,
            &scene_color_view,
            &post_sampler,
            bloom.view(),
        );

        let post_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("OgreWM PostProcess Shader"),
            source: wgpu::ShaderSource::Wgsl(POSTPROCESS_WGSL_SOURCE.into()),
        });
        let post_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("OgreWM PostProcess PipelineLayout"),
            bind_group_layouts: &[&post_bind_group_layout],
            push_constant_ranges: &[],
        });
        let post_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("OgreWM PostProcess Pipeline"),
            layout: Some(&post_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &post_shader,
                entry_point: Some("vs_fullscreen"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &post_shader,
                entry_point: Some("fs_post"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: surface_format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let clear_color = wgpu::Color {
            r: config.clear_color[0],
            g: config.clear_color[1],
            b: config.clear_color[2],
            a: config.clear_color[3],
        };

        Ok(Self {
            graph: None,
            #[cfg(target_os = "android")]
            acquisition: None,
            #[cfg(target_os = "android")]
            paced_frames: 0,
            #[cfg(target_os = "android")]
            schedule: scheduler::Scheduler::default(),
            #[cfg(target_os = "android")]
            surface: std::sync::Arc::new(surface),
            #[cfg(not(target_os = "android"))]
            surface,
            surface_config,
            device,
            queue,
            backend,
            timer: None,
            #[cfg(target_os = "android")]
            subpixel_bits: if vulkan::enabled(backend) {
                vulkan::subpixel_bits(&adapter)
            } else {
                0
            },
            vulkan: vulkan::enabled(backend).then(|| Box::new(vulkan::VulkanFrame::new())),
            clear_color,
            compositor: default_compositor,
            scene_color_format,
            msaa4_supported,
            active_msaa_samples,
            _scene_color_texture: scene_color_texture,
            scene_color_view,
            _scene_msaa_texture,
            scene_msaa_view,
            _depth_texture: depth_texture,
            depth_view,
            _shadow_texture: shadow_texture,
            shadow_view,
            shadow_pipeline,
            shadow_cache,
            animated: scene_pipelines.animated,
            shadow_extent: None,
            pbr_pipeline: scene_pipelines.pbr_pipeline,
            masked_pipelines: scene_pipelines.masked_pipelines,
            pose_pipelines: scene_pipelines.pose_pipelines,
            pbr_double_sided_pipeline: scene_pipelines.pbr_double_sided_pipeline,
            pbr_transparent_pipeline: scene_pipelines.pbr_transparent_pipeline,
            skybox_pipeline: scene_pipelines.skybox_pipeline,
            debug_pipeline: scene_pipelines.debug_pipeline,
            bloom,
            post_pipeline,
            debug_flags: DebugDrawFlags::default(),
            debug_batch: DebugLineBatch::new(),
            debug_vertex_buffer,
            debug_vertex_capacity,
            camera_buffer,
            shadow_cascade_buffer,
            shadow_cascade_stride,
            light_buffer,
            skin_buffer,
            skin_stride,
            skin_capacity,
            skin_staging,
            last_camera: None,
            last_lights: None,
            last_cascades: Vec::new(),
            ibl,
            frame_bind_group_layout,
            shadow_bind_group_layout,
            shadow_sampler,
            frame_bind_group,
            shadow_bind_group,
            material_bind_group_layout,
            material_buffer,
            material_stride,
            material_capacity: INITIAL_BATCH_CAPACITY,
            material_frame: MaterialFrame::default(),
            cascade_staging: vec![0; shadow_cascade_stride as usize * SHADOW_ATLAS_TILES],
            last_post: None,
            material_sampler,
            default_white_tex,
            default_normal_tex,
            default_orm_tex,
            gpu_textures: HashMap::new(),
            material_bind_group_cache: HashMap::new(),
            instance_buffer,
            stream_instances: vec![],
            blend_weights: HashMap::new(),
            instance_capacity: INITIAL_INSTANCE_CAPACITY,
            post_bind_group_layout,
            post_uniform_buffer,
            post_sampler,
            post_bind_group,
            gpu_meshes: HashMap::new(),
        })
    }

    /// Opt into conservative per-caster depth culling. Distances in view-space
    /// metres from the model origin towards/away from the camera must include
    /// deformation, the shadow projected onto every receiver and the PCF border.
    /// Clear this hint on camera, light or layout changes that invalidate it.
    pub fn set_shadow_extent(&mut self, towards: f32, away: f32) {
        self.shadow_extent =
            (towards.is_finite() && away.is_finite() && towards > 0.0 && away > 0.0)
                .then_some([towards, away]);
    }

    /// Share local deformation with matching non-casting copies on WebGPU.
    /// Enabled by default where supported. Single draws keep position-only
    /// shadow preparation regardless of this setting.
    pub fn set_pose_reuse(&mut self, enabled: bool) -> bool {
        if let Some(cache) = &mut self.shadow_cache {
            cache.reuse = enabled;
            enabled
        } else {
            false
        }
    }

    /// Allocated scratch for shadow positions and prepared poses. Excludes
    /// resident assets, targets and uniforms. Zero for unsupported backends.
    pub fn pose_buffer_bytes(&self) -> u32 {
        self.shadow_cache
            .as_ref()
            .and_then(ShadowCache::output)
            .map_or(0, |buffer| buffer.size() as u32)
    }

    /// Redirect Android Vulkan frames to a full-resolution texture, including
    /// all postprocessing. Returns false on other backends. Disable to resume
    /// presentation and release both textures. This does not wait for the GPU.
    #[cfg(target_os = "android")]
    pub fn set_offscreen_capture(&mut self, enabled: bool) -> bool {
        let Some(frame) = self.vulkan.as_deref_mut() else {
            return false;
        };
        if frame.capture.is_some() != enabled {
            self.schedule.reset();
            frame.capture =
                enabled.then(|| vulkan::Capture::new(&self.device, &self.surface_config));
        }
        true
    }

    /// Latest queued offscreen copy. Read only after rendering a frame at
    /// the current size. The next captured frame overwrites the same texture.
    #[cfg(target_os = "android")]
    pub fn captured_frame(&self) -> Option<&wgpu::Texture> {
        Some(&self.vulkan.as_ref()?.capture.as_ref()?.snapshot)
    }

    /// Select "auto", "single" or "split" on a Vulkan renderer built with
    /// adaptive queue support and automatic pacing. Unknown or unsupported
    /// selectors return false without changing policy. Capture is independent.
    #[cfg(target_os = "android")]
    pub fn set_android_submission(&mut self, mode: &str) -> bool {
        self.vulkan.is_some()
            && option_env!("OGRE_ANDROID_VULKAN_QUEUE") == Some("adaptive")
            && option_env!("OGRE_ANDROID_VULKAN_PACING") == Some("auto")
            && self.schedule.select(mode)
    }

    /// Display frames with at least 2.5 ms of exposed acquisition wait,
    /// frames with a delayed sampled completion, and trials started.
    /// Only auto samples completions and starts trials.
    #[cfg(target_os = "android")]
    pub fn android_scheduler_pressure(&self) -> [u64; 3] {
        self.schedule.pressure
    }

    /// Under automatic pacing, returns successful combined frames, split
    /// frames and policy switches, plus the latest driver acquisition time
    /// in microseconds (including any retry, excluding thread scheduling).
    /// Counters span resize and capture. Capture frames are excluded.
    #[cfg(target_os = "android")]
    pub fn android_schedule_stats(&self) -> ([u32; 3], u64) {
        (self.schedule.counts, self.schedule.driver_us)
    }

    /// Completed acquisition requests, pose dispatches in the last frame,
    /// and whether the HDR bloom chain uses one texture. No GPU readback.
    #[cfg(target_os = "android")]
    pub fn android_frame_stats(&self) -> [u32; 3] {
        let dispatches = self
            .shadow_cache
            .as_ref()
            .filter(|_| self.graph.is_some_and(|p| p.runs(Pass::Skin)))
            .map_or(0, ShadowCache::dispatch_count);
        [
            self.paced_frames,
            dispatches,
            u32::from(self.bloom.uses_mip_chain()),
        ]
    }

    /// Read input triangles, submitted triangles and scratch bytes after
    /// a diagnostic run. This waits for GPU completion. Never call per frame.
    #[cfg(target_os = "android")]
    pub fn coverage_stats(&self) -> Option<[u32; 3]> {
        self.animated
            .as_ref()?
            .coverage_stats(&self.device, &self.queue)
    }

    pub fn animated_stats(&self) -> [u32; 2] {
        self.animated
            .as_ref()
            .map_or([0, 0], animated::Animated::stats)
    }

    /// Enables asynchronous GPU pass timing (`TIMESTAMP_QUERY`) on any supported backend
    /// (WebGPU, Metal, Vulkan). Disabling releases the query set and staging buffers.
    pub fn profile(&mut self, enabled: bool) -> bool {
        if !enabled {
            self.timer = None;
        } else if self.timer.is_none() {
            self.timer = GpuTimer::new(&self.device, &self.queue);
        }
        self.timer.is_some()
    }

    /// Returns the most recently completed sample without waiting on the queue.
    pub fn gpu_times(&mut self) -> Option<GpuTimings> {
        self.timer.as_mut()?.collect()
    }

    /// Returns the latest completed GPU stage breakdown without draining the device.
    /// Check `times.frame` to distinguish a new sample from the previous one.
    pub fn gpu_profile(&mut self) -> Option<crate::GpuProfile> {
        self.timer.as_mut()?.collect_profile()
    }

    /// Wait for submitted GPU work at a native benchmark boundary or teardown.
    /// This is a blocking operation and should not be called once per frame.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn wait_for_completion(&self) {
        self.device.poll(wgpu::Maintain::Wait);
    }

    pub const fn backend(&self) -> BackendKind {
        self.backend
    }

    pub const fn active_msaa_samples(&self) -> u32 {
        self.active_msaa_samples
    }

    pub const fn compositor(&self) -> &CompositorConfig {
        &self.compositor
    }

    pub fn set_compositor(&mut self, config: CompositorConfig) {
        if config.environment != self.compositor.environment {
            self.ibl.upload_preset(&self.queue, config.environment);
        }
        let next_msaa = if config.msaa_samples >= 4 && self.msaa4_supported {
            4
        } else {
            1
        };
        if next_msaa != self.active_msaa_samples {
            self.active_msaa_samples = next_msaa;
            let w = self.surface_config.width.max(1);
            let h = self.surface_config.height.max(1);
            if next_msaa > 1 {
                let (tex, view) = create_msaa_color_texture(
                    &self.device,
                    w,
                    h,
                    self.scene_color_format,
                    next_msaa,
                );
                self._scene_msaa_texture = Some(tex);
                self.scene_msaa_view = Some(view);
            } else {
                self._scene_msaa_texture = None;
                self.scene_msaa_view = None;
            }
            let (depth_tex, depth_view) = create_depth_texture(&self.device, w, h, next_msaa);
            self._depth_texture = depth_tex;
            self.depth_view = depth_view;
            let rebuilt = create_scene_pipelines(
                &self.device,
                &self.frame_bind_group_layout,
                &self.material_bind_group_layout,
                self.scene_color_format,
                next_msaa,
                self.shadow_cache.is_some(),
            );
            self.animated = rebuilt.animated;
            self.pbr_pipeline = rebuilt.pbr_pipeline;
            self.masked_pipelines = rebuilt.masked_pipelines;
            self.pose_pipelines = rebuilt.pose_pipelines;
            self.pbr_double_sided_pipeline = rebuilt.pbr_double_sided_pipeline;
            self.pbr_transparent_pipeline = rebuilt.pbr_transparent_pipeline;
            self.skybox_pipeline = rebuilt.skybox_pipeline;
            self.debug_pipeline = rebuilt.debug_pipeline;
        }
        self.compositor = config;
    }

    /// Uploads a custom Radiance `.hdr` Equirectangular image into the Split-Sum IBL mip chain.
    pub fn load_hdr_environment(&mut self, hdr_bytes: &[u8]) -> Result<(), RenderError> {
        let hdr = parse_radiance_hdr(hdr_bytes)?;
        self.ibl.upload_hdr_image(&self.queue, &hdr);
        Ok(())
    }

    /// Uploads the active skeletal joint matrix palette (`<= 64` joints) into slot `1`
    /// (convenience wrapper for single-skeleton scenes).
    pub fn update_skin_matrices(&mut self, matrices: &[Mat4]) {
        self.update_skin_palette(1, matrices);
    }

    /// Uploads an independent skeleton's joint matrix palette (`<= 64` joints) into dynamic `slot`.
    /// Slot `0` is reserved for identity (unskinned meshes); animated characters use `1..N`.
    pub fn update_skin_palette(&mut self, slot: u32, matrices: &[Mat4]) {
        let slot_idx = slot as usize;
        self.ensure_skin_capacity(slot_idx + 1);
        let uniform = SkinUniform::from_matrices(matrices);
        let bytes = bytemuck::bytes_of(&uniform);
        let offset = slot_idx * (self.skin_stride as usize);
        if let Some(frame) = &mut self.vulkan {
            frame.palettes.stage(
                &mut self.skin_staging,
                self.skin_stride as usize,
                slot_idx,
                bytes,
            );
        } else {
            self.skin_staging[offset..offset + bytes.len()].copy_from_slice(bytes);
            self.queue
                .write_buffer(&self.skin_buffer, offset as u64, bytes);
        }
    }

    fn ensure_skin_capacity(&mut self, required: usize) {
        if required <= self.skin_capacity {
            return;
        }
        let next_cap = required.next_power_of_two().max(INITIAL_SKIN_CAPACITY);
        let old_cap = self.skin_capacity;
        self.skin_staging
            .resize(next_cap * (self.skin_stride as usize), 0);
        let identity = SkinUniform::identity();
        let id_bytes = bytemuck::bytes_of(&identity);
        for slot in old_cap..next_cap {
            let off = slot * (self.skin_stride as usize);
            self.skin_staging[off..off + id_bytes.len()].copy_from_slice(id_bytes);
        }
        self.skin_buffer = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("OgreWM Dynamic Skin Palette Buffer"),
                contents: &self.skin_staging,
                usage: wgpu::BufferUsages::UNIFORM
                    | wgpu::BufferUsages::COPY_DST
                    | if self.vulkan.is_some() {
                        shadow_cache::palette_usage()
                    } else {
                        wgpu::BufferUsages::empty()
                    },
            });
        self.skin_capacity = next_cap;
        if let Some(frame) = &mut self.vulkan {
            frame.palettes.reset();
        }
        if let Some(cache) = &mut self.shadow_cache {
            cache.invalidate()
        }
        self.shadow_bind_group = create_shadow_bind_group(
            &self.device,
            &self.shadow_bind_group_layout,
            &self.shadow_cascade_buffer,
            &self.skin_buffer,
        );
        self.frame_bind_group = create_frame_bind_group(
            &self.device,
            &self.frame_bind_group_layout,
            &self.camera_buffer,
            &self.light_buffer,
            &self.shadow_view,
            &self.shadow_sampler,
            &self.skin_buffer,
            &self.ibl,
        );
    }

    pub fn set_clear_color(&mut self, r: f64, g: f64, b: f64, a: f64) {
        self.clear_color = wgpu::Color { r, g, b, a };
    }

    pub fn set_debug_flags(&mut self, flags: DebugDrawFlags) {
        self.debug_flags = flags;
    }

    pub const fn debug_flags(&self) -> DebugDrawFlags {
        self.debug_flags
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        let w = width.max(1);
        let h = height.max(1);
        if self.surface_config.width == w && self.surface_config.height == h {
            return;
        }
        #[cfg(target_os = "android")]
        self.schedule.reset();
        self.surface_config.width = w;
        self.surface_config.height = h;
        self.surface.configure(&self.device, &self.surface_config);
        if let Some(frame) = self.vulkan.as_deref_mut().filter(|f| f.capture.is_some()) {
            frame.capture = Some(vulkan::Capture::new(&self.device, &self.surface_config));
        }

        let (scene_tex, scene_view) =
            create_scene_color_texture(&self.device, w, h, self.scene_color_format);
        self._scene_color_texture = scene_tex;
        self.scene_color_view = scene_view;

        if self.active_msaa_samples > 1 {
            let (msaa_tex, msaa_view) = create_msaa_color_texture(
                &self.device,
                w,
                h,
                self.scene_color_format,
                self.active_msaa_samples,
            );
            self._scene_msaa_texture = Some(msaa_tex);
            self.scene_msaa_view = Some(msaa_view);
        } else {
            self._scene_msaa_texture = None;
            self.scene_msaa_view = None;
        }

        let (depth_texture, depth_view) =
            create_depth_texture(&self.device, w, h, self.active_msaa_samples);
        self._depth_texture = depth_texture;
        self.depth_view = depth_view;

        self.bloom.resize(
            &self.device,
            &self.queue,
            w,
            h,
            &self.scene_color_view,
            &self.post_sampler,
        );

        self.post_bind_group = create_post_bind_group(
            &self.device,
            &self.post_bind_group_layout,
            &self.post_uniform_buffer,
            &self.scene_color_view,
            &self.post_sampler,
            self.bloom.view(),
        );
    }

    pub fn upload_mesh(&mut self, mesh_id: u32, mesh: &MeshData) {
        if let Some(cache) = &mut self.shadow_cache {
            cache.invalidate()
        }
        let gpu_mesh = GpuMesh::from_mesh_data(&self.device, mesh);
        self.gpu_meshes.insert(mesh_id, gpu_mesh);
    }

    /// Upload a mesh with optional per-vertex linear tint, sharing no mutable state.
    pub fn upload_stream(&mut self, id: u32, vertices: &[StreamVertex], indices: &[u32]) {
        if let Some(cache) = &mut self.shadow_cache {
            cache.invalidate()
        }
        self.gpu_meshes.insert(
            id,
            GpuMesh::from_stream(&self.device, vertices, indices, self.shadow_cache.is_some()),
        );
    }

    /// Share both handles for immutable bind poses. The caller owns the
    /// invariant that no CPU vertex or topology writes follow this operation.
    pub fn share_stream(&mut self, id: u32, base: u32) -> bool {
        let Some(source) = self.gpu_meshes.get(&base) else {
            return false;
        };
        let view = GpuMesh {
            vertex_buffer: source.vertex_buffer.clone(),
            index_buffer: source.index_buffer.clone(),
            index_count: source.index_count,
        };
        if let Some(cache) = &mut self.shadow_cache {
            cache.invalidate()
        }
        self.gpu_meshes.insert(id, view);
        true
    }

    /// Allocate only a vertex stream. A cloned wgpu handle references the original index buffer.
    pub fn instance_stream(&mut self, id: u32, base: u32, vertices: &[StreamVertex]) -> bool {
        let Some(source) = self.gpu_meshes.get(&base) else {
            return false;
        };
        if std::mem::size_of_val(vertices) as u64 != source.vertex_buffer.size() {
            return false;
        }
        let mesh = GpuMesh {
            vertex_buffer: self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("OgreWM Instance VertexBuffer"),
                    contents: bytemuck::cast_slice(vertices),
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                }),
            index_buffer: source.index_buffer.clone(),
            index_count: source.index_count,
        };
        if let Some(cache) = &mut self.shadow_cache {
            cache.invalidate()
        }
        self.gpu_meshes.insert(id, mesh);
        true
    }

    /// Reorder a resident stream at bind time, before sharing its index buffer.
    /// Neither handle is replaced. Callers must supply a permutation of the original vertices.
    pub fn reorder_stream(&mut self, id: u32, vertices: &[StreamVertex], indices: &[u32]) -> bool {
        let Some(mesh) = self.gpu_meshes.get(&id) else {
            return false;
        };
        if size_of_val(vertices) as u64 != mesh.vertex_buffer.size()
            || size_of_val(indices) as u64 != mesh.index_buffer.size()
            || indices.iter().any(|&i| i as usize >= vertices.len())
        {
            return false;
        }
        self.queue
            .write_buffer(&mesh.vertex_buffer, 0, bytemuck::cast_slice(vertices));
        self.queue
            .write_buffer(&mesh.index_buffer, 0, bytemuck::cast_slice(indices));
        true
    }

    /// Update sparse per-vertex position and normal weights without re-uploading vertices.
    pub fn set_stream_blend(&mut self, id: u32, weights: [f32; 12]) {
        self.blend_weights.insert(id, weights);
    }

    /// Write a checked vertex range while preserving topology and both buffer handles.
    pub fn update_vertex_range(&mut self, id: u32, first: u32, vertices: &[StreamVertex]) -> bool {
        let Some(mesh) = self.gpu_meshes.get(&id) else {
            return false;
        };
        let offset = u64::from(first) * size_of::<StreamVertex>() as u64;
        let bytes = bytemuck::cast_slice(vertices);
        if offset + bytes.len() as u64 > mesh.vertex_buffer.size() {
            return false;
        }
        if !bytes.is_empty() {
            self.queue.write_buffer(&mesh.vertex_buffer, offset, bytes);
        }
        true
    }

    /// Update only vertex data for an existing immutable glTF primitive.
    pub fn update_morphed_mesh(&mut self, mesh_id: u32, base: &MeshData, weights: &[f32]) {
        let vertices = base
            .morphed_vertices(weights)
            .into_iter()
            .enumerate()
            .map(|(i, v)| {
                let mut sv = StreamVertex::from(v);
                if let Some(&t) = base.tangents.get(i) {
                    sv.tangent_packed = pack_tangent_f32(t);
                }
                sv
            })
            .collect::<Vec<_>>();
        if !self.update_vertex_range(mesh_id, 0, &vertices) {
            self.upload_stream(mesh_id, &vertices, &base.indices);
        }
    }

    pub fn upload_texture(&mut self, texture_id: u32, texture: &TextureData) {
        let gpu_tex = GpuTexture::from_texture_data(&self.device, &self.queue, texture);
        self.gpu_textures.insert(texture_id, gpu_tex);
        self.material_bind_group_cache.clear();
    }

    /// Releases a GPU mesh buffer from VRAM. Returns `true` if the mesh was resident.
    pub fn unload_mesh(&mut self, mesh_id: u32) -> bool {
        if let Some(cache) = &mut self.shadow_cache {
            cache.invalidate()
        }
        self.blend_weights.remove(&mesh_id);
        self.gpu_meshes.remove(&mesh_id).is_some()
    }

    /// Releases a GPU texture from VRAM and invalidates cached material bind groups.
    pub fn unload_texture(&mut self, texture_id: u32) -> bool {
        let removed = self.gpu_textures.remove(&texture_id).is_some();
        if removed {
            self.material_bind_group_cache.clear();
        }
        removed
    }

    /// Garbage-collects GPU meshes and textures not referenced in the active sets.
    /// Returns `(meshes_freed, textures_freed)`.
    pub fn gc_unused_resources(
        &mut self,
        active_meshes: &HashSet<u32>,
        active_textures: &HashSet<u32>,
    ) -> (usize, usize) {
        if let Some(cache) = &mut self.shadow_cache {
            cache.invalidate()
        }
        let before_m = self.gpu_meshes.len();
        self.gpu_meshes.retain(|id, _| active_meshes.contains(id));
        let freed_m = before_m - self.gpu_meshes.len();

        let before_t = self.gpu_textures.len();
        self.gpu_textures
            .retain(|id, _| active_textures.contains(id));
        let freed_t = before_t - self.gpu_textures.len();
        if freed_t > 0 {
            self.material_bind_group_cache.clear();
        }
        (freed_m, freed_t)
    }

    pub fn resource_stats(&self) -> GpuResourceStats {
        GpuResourceStats {
            mesh_count: self.gpu_meshes.len(),
            texture_count: self.gpu_textures.len(),
            material_bind_group_count: self.material_bind_group_cache.len(),
        }
    }

    /// Lazily uploads only meshes referenced by the current frame's visible batches so
    /// [`gc_unused_resources`] stays effective instead of re-uploading evicted meshes next frame.
    fn ensure_active_meshes_uploaded(&mut self, batches: &[InstancedBatch], meshes: &[MeshData]) {
        for batch in batches {
            let id = batch.mesh_id.0;
            if !self.gpu_meshes.contains_key(&id) {
                if let Some(mesh) = meshes.get(id as usize) {
                    self.upload_mesh(id, mesh);
                }
            }
        }
    }

    /// Lazily uploads only textures referenced by materials active in the current frame's batches.
    fn ensure_active_textures_uploaded(
        &mut self,
        batches: &[InstancedBatch],
        materials: &[PbrMaterial],
        textures: &[TextureData],
    ) {
        for batch in batches {
            let Some(mat) = materials.get(batch.material_id.0 as usize) else {
                continue;
            };
            let tex_ids = [
                mat.base_color_texture,
                mat.normal_texture,
                mat.metallic_roughness_texture.or(mat.occlusion_texture),
                mat.emissive_texture,
            ];
            for tex_id in tex_ids.into_iter().flatten() {
                if !self.gpu_textures.contains_key(&tex_id) {
                    if let Some(tex) = textures.get(tex_id as usize) {
                        self.upload_texture(tex_id, tex);
                    }
                }
            }
        }
    }

    fn ensure_material_capacity(&mut self, required: usize) {
        if required <= self.material_capacity {
            return;
        }
        let next_cap = required.next_power_of_two().max(INITIAL_BATCH_CAPACITY);
        self.material_buffer = create_material_buffer(&self.device, self.material_stride, next_cap);
        self.material_capacity = next_cap;
        // All slots must be populated on the replacement buffer.
        self.material_frame.uniforms.clear();
        self.material_bind_group_cache.clear();
    }

    fn ensure_instance_capacity(&mut self, required: usize) {
        if required <= self.instance_capacity {
            return;
        }
        let next_cap = required.next_power_of_two().max(INITIAL_INSTANCE_CAPACITY);
        self.instance_buffer = create_instance_buffer(&self.device, next_cap);
        if let Some(frame) = &mut self.vulkan {
            frame.instances.clear();
        }
        self.instance_capacity = next_cap;
    }

    fn get_or_create_material_bind_group(
        &mut self,
        albedo_id: Option<u32>,
        normal_id: Option<u32>,
        orm_id: Option<u32>,
        emissive_id: Option<u32>,
    ) {
        let key = (albedo_id, normal_id, orm_id, emissive_id);
        if self.material_bind_group_cache.contains_key(&key) {
            return;
        }
        let albedo_view = albedo_id
            .and_then(|id| self.gpu_textures.get(&id))
            .map(|t| &t.view)
            .unwrap_or(&self.default_white_tex.view);
        let normal_view = normal_id
            .and_then(|id| self.gpu_textures.get(&id))
            .map(|t| &t.view)
            .unwrap_or(&self.default_normal_tex.view);
        let orm_view = orm_id
            .and_then(|id| self.gpu_textures.get(&id))
            .map(|t| &t.view)
            .unwrap_or(&self.default_orm_tex.view);
        let emissive_view = emissive_id
            .and_then(|id| self.gpu_textures.get(&id))
            .map(|t| &t.view)
            .unwrap_or(&self.default_white_tex.view);

        let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("OgreWM Material BindGroup"),
            layout: &self.material_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &self.material_buffer,
                        offset: 0,
                        size: NonZeroU64::new(size_of::<MaterialUniform>() as u64),
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(albedo_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(normal_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(orm_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(emissive_view),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::Sampler(&self.material_sampler),
                },
            ],
        });
        self.material_bind_group_cache.insert(key, bg);
    }

    /// Executes Shadow Map -> Instanced PBR Scene -> Compositor Post-Process passes.
    pub fn render_instanced(
        &mut self,
        scene: &SceneManager,
        instances: &[InstanceData],
        batches: &[InstancedBatch],
        meshes: &[MeshData],
        materials: &[PbrMaterial],
        textures: &[TextureData],
    ) -> Result<FrameRenderStats, RenderError> {
        if !meshes.is_empty() {
            self.ensure_active_meshes_uploaded(batches, meshes);
        }
        if !textures.is_empty() {
            self.ensure_active_textures_uploaded(batches, materials, textures);
        }
        self.ensure_material_capacity(batches.len().min(materials.len().saturating_add(1)));
        self.ensure_instance_capacity(instances.len().max(1));

        let fallback_cam;
        let active_camera = if let Some(camera) = scene.active_camera() {
            camera
        } else {
            fallback_cam = Camera::new_perspective(
                "FallbackCamera",
                self.surface_config.width as f32 / self.surface_config.height as f32,
            );
            &fallback_cam
        };
        let primary_dir_light = scene
            .lights()
            .iter()
            .find(|l| matches!(l.light_type, ogre_core::LightType::Directional))
            .or_else(|| scene.lights().first());
        let (cascade_vps, cascade_splits) = compute_csm_light_vps(active_camera, primary_dir_light);
        let spot_shadow = primary_spot_light_slot(scene.lights())
            .map(|(slot, light)| (slot, compute_spot_light_vp(light)));
        let cam_uniform = CameraUniform::from_camera_full(
            active_camera,
            cascade_vps,
            cascade_splits,
            spot_shadow,
            &self.compositor,
        );
        let light_uniform = LightArrayUniform::from_scene_manager(scene, &self.compositor);
        let post_uniform = CompositorUniform::from_config(
            &self.compositor,
            self.surface_config.width,
            self.surface_config.height,
            self.surface_config.format.is_srgb(),
        );

        let plan = graph::Plan::get(
            &mut self.graph,
            graph::Key {
                shadows: light_uniform.shadow_params[0] > 0.0 && !batches.is_empty(),
                skin: self.shadow_cache.is_some(),
                coverage: self.animated.is_some() && vulkan::coverage_enabled(),
                msaa: self.scene_msaa_view.is_some(),
                bloom: self.compositor.bloom_intensity > 0.001,
                capture: self
                    .vulkan
                    .as_ref()
                    .is_some_and(|frame| frame.capture.is_some()),
            },
        );
        let draw_shadows = plan.runs(Pass::Shadow);
        let mode = option_env!("OGRE_ANDROID_VULKAN_QUEUE");
        let combined = self.vulkan.is_some() && vulkan::single_submit(mode, plan.runs(Pass::Copy));
        #[cfg(target_os = "android")]
        let automatic = self.vulkan.is_some()
            && mode == Some("adaptive")
            && option_env!("OGRE_ANDROID_VULKAN_PACING") == Some("auto")
            && plan.runs(Pass::Present);
        #[cfg(target_os = "android")]
        let combined = if automatic {
            self.schedule.begin(std::time::Instant::now())
        } else {
            combined
        };
        // Only a combined submission can overlap the wait with command
        // recording. wgpu takes a fence write lock during submission.
        #[cfg(target_os = "android")]
        let acquiring_early = if combined
            && plan.runs(Pass::Present)
            && (automatic || option_env!("OGRE_ANDROID_VULKAN_PACING") == Some("1"))
        {
            if self.acquisition.is_none() {
                let surface = self.surface.clone();
                self.acquisition =
                    pacing::Acquisition::spawn(move || surface.get_current_texture());
            }
            self.acquisition.as_mut().is_some_and(|p| p.begin())
        } else {
            false
        };
        let active_shadow_tiles = if spot_shadow.is_some() {
            SHADOW_ATLAS_TILES
        } else {
            SHADOW_CASCADE_COUNT
        };
        if draw_shadows {
            for (i, vp) in cascade_vps.iter().enumerate() {
                let cu = ShadowCascadeUniform::from_matrix(*vp);
                let b = bytemuck::bytes_of(&cu);
                let off = i * self.shadow_cascade_stride as usize;
                self.cascade_staging[off..off + b.len()].copy_from_slice(b);
            }
            if let Some((_, spot_vp)) = spot_shadow {
                let cu = ShadowCascadeUniform::from_matrix(spot_vp);
                let b = bytemuck::bytes_of(&cu);
                let off = SHADOW_CASCADE_COUNT * self.shadow_cascade_stride as usize;
                self.cascade_staging[off..off + b.len()].copy_from_slice(b);
            }
            if self.last_cascades != self.cascade_staging {
                self.queue
                    .write_buffer(&self.shadow_cascade_buffer, 0, &self.cascade_staging);
                self.last_cascades.clone_from(&self.cascade_staging);
            }
        }
        let camera = bytemuck::bytes_of(&cam_uniform);
        if self.last_camera.as_ref().map(bytemuck::bytes_of) != Some(camera) {
            self.queue.write_buffer(&self.camera_buffer, 0, camera);
            self.last_camera = Some(cam_uniform);
        }
        let lights = bytemuck::bytes_of(&light_uniform);
        if self.last_lights.as_ref().map(bytemuck::bytes_of) != Some(lights) {
            self.queue.write_buffer(&self.light_buffer, 0, lights);
            self.last_lights = Some(light_uniform);
        }
        let post_bytes = bytemuck::bytes_of(&post_uniform);
        if self.last_post.as_ref().map(bytemuck::bytes_of) != Some(post_bytes) {
            self.queue
                .write_buffer(&self.post_uniform_buffer, 0, post_bytes);
            self.last_post = Some(post_uniform);
        }

        self.stream_instances.clear();
        if !instances.is_empty() {
            self.stream_instances
                .extend(instances.iter().map(|&transform| StreamInstance {
                    transform,
                    blend: [0.; 12],
                }));
            for batch in batches {
                if let Some(&blend) = self.blend_weights.get(&batch.mesh_id.0) {
                    let start = batch.first_instance as usize;
                    if let Some(items) = self
                        .stream_instances
                        .get_mut(start..start.saturating_add(batch.instance_count as usize))
                    {
                        for item in items {
                            item.blend = blend;
                        }
                    }
                }
            }
        }

        let dirty = self.material_frame.prepare(
            batches,
            materials,
            instances,
            active_camera.position,
            self.material_stride as usize,
        );
        for i in 0..self.material_frame.keys.len() {
            let (albedo, normal, orm, emissive) = self.material_frame.keys[i];
            self.get_or_create_material_bind_group(albedo, normal, orm, emissive);
        }
        if !dirty.is_empty() {
            self.queue.write_buffer(
                &self.material_buffer,
                dirty.start as u64,
                &self.material_frame.uniforms[dirty],
            );
        }

        // Only Android Vulkan submits the offscreen passes independently.
        // All other backends retain their original single submission.
        let mut output = if self.vulkan.is_none() {
            let Some(output) =
                acquire_image(&self.surface, &self.device, &self.surface_config, false)?
            else {
                return Ok(FrameRenderStats::default());
            };
            Some(output)
        } else {
            None
        };

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some(if combined {
                    "OgreWM Vulkan frame"
                } else if self.vulkan.is_some() {
                    "OgreWM Vulkan scene"
                } else {
                    "OgreWM Compositor Frame Encoder"
                }),
            });
        let instance_bytes = bytemuck::cast_slice(&self.stream_instances);
        if let Some(frame) = self.vulkan.as_deref_mut() {
            frame.palettes.flush(
                self.skin_stride as usize,
                size_of::<SkinUniform>(),
                |span| {
                    frame
                        .belt
                        .write_buffer(
                            &mut encoder,
                            &self.skin_buffer,
                            span.start as u64,
                            NonZeroU64::new(span.len() as u64).unwrap(),
                            &self.device,
                        )
                        .copy_from_slice(&self.skin_staging[span]);
                },
            );
            frame.upload_instances(
                &self.device,
                &mut encoder,
                &self.instance_buffer,
                instance_bytes,
            );
        } else if !instance_bytes.is_empty() {
            self.queue
                .write_buffer(&self.instance_buffer, 0, instance_bytes);
        }

        let debug_vertex_count = if self.debug_flags.any_enabled() {
            self.debug_batch.build_for_scene(scene, self.debug_flags);
            let verts = self.debug_batch.vertices();
            if !verts.is_empty() {
                if verts.len() > self.debug_vertex_capacity {
                    let next = verts.len().next_power_of_two().max(512);
                    self.debug_vertex_buffer = create_debug_vertex_buffer(&self.device, next);
                    self.debug_vertex_capacity = next;
                }
                self.queue
                    .write_buffer(&self.debug_vertex_buffer, 0, bytemuck::cast_slice(verts));
            }
            verts.len() as u32
        } else {
            0
        };

        let mut timing = self.timer.as_mut().and_then(GpuTimer::begin);
        // Pass 1: 3-Cascade Directional Shadow Map Atlas (1536x512, single render pass via viewports)
        if draw_shadows {
            if let Some(cache) = self.shadow_cache.as_mut().filter(|_| plan.runs(Pass::Skin)) {
                cache.prepare(
                    &self.device,
                    &self.queue,
                    self.vulkan.as_mut().map(|frame| &mut frame.belt),
                    &mut encoder,
                    batches,
                    &self.gpu_meshes,
                    &self.stream_instances,
                    &self.skin_buffer,
                    self.skin_stride,
                    timing.as_mut(),
                );
            }
            let mut shadow_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("OgreWM CSM Shadow RenderPass"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.shadow_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: plan.store(Resource::Atlas),
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: timing.as_mut().map(|t| t.render(RenderStage::Shadow)),
                occlusion_query_set: None,
            });

            shadow_pass.set_pipeline(&self.shadow_pipeline);
            shadow_pass.set_vertex_buffer(1, self.instance_buffer.slice(..));

            let mut cached = false;
            let mut prepared_indices = None;
            let mut depth_instances = self
                .shadow_cache
                .as_ref()
                .and_then(ShadowCache::depth_instances);
            for tile_idx in 0..active_shadow_tiles {
                let tile_x = (tile_idx as u32) * SHADOW_TILE_SIZE;
                shadow_pass.set_viewport(
                    tile_x as f32,
                    0.0,
                    SHADOW_TILE_SIZE as f32,
                    SHADOW_TILE_SIZE as f32,
                    0.0,
                    1.0,
                );
                shadow_pass.set_scissor_rect(tile_x, 0, SHADOW_TILE_SIZE, SHADOW_TILE_SIZE);
                let dyn_off = (tile_idx as u32) * (self.shadow_cascade_stride as u32);

                // The cascade/spot offset changes at every tile boundary.
                let mut bound_skin = None;
                let mut bound_mesh = None;
                for (index, batch) in batches.iter().enumerate() {
                    if !batch.cast_shadows || batch.instance_count == 0 {
                        continue;
                    }
                    // A grouped draw can span multiple depths. Keep all tiles for it.
                    if tile_idx < SHADOW_CASCADE_COUNT {
                        if let Some(extent) =
                            self.shadow_extent.filter(|_| batch.instance_count == 1)
                        {
                            let origin = ogre_core::Vec3::from_slice(
                                &instances[batch.first_instance as usize].model_col3,
                            );
                            let depth = (origin - active_camera.position)
                                .dot(ogre_core::Vec3::from_slice(&cam_uniform.camera_forward));
                            if !shadow_overlaps(depth, extent, tile_idx, &cascade_splits) {
                                continue;
                            }
                        }
                    }
                    let Some(gpu_mesh) = self.gpu_meshes.get(&batch.mesh_id.0) else {
                        continue;
                    };
                    if gpu_mesh.index_count == 0 {
                        continue;
                    }
                    let prepared = self.shadow_cache.as_ref().and_then(|cache| {
                        cache
                            .prepared(index)
                            .map(|(buffer, base)| (&cache.pipeline, buffer, base))
                    });
                    if let (Some(instances), Some((_, _, base))) = (&mut depth_instances, prepared)
                    {
                        instances.push(gpu_mesh, base as u32);
                        continue;
                    }
                    // vs_prepared reads world positions and the cascade only.
                    let skin_off = if prepared.is_some() {
                        0
                    } else {
                        (batch.skin_index as usize).min(self.skin_capacity - 1) as u32
                            * self.skin_stride as u32
                    };
                    if bound_skin != Some(skin_off) {
                        shadow_pass.set_bind_group(
                            0,
                            &self.shadow_bind_group,
                            &[dyn_off, skin_off],
                        );
                        bound_skin = Some(skin_off);
                    }
                    if let Some((pipeline, positions, base)) = prepared {
                        if !cached {
                            shadow_pass.set_pipeline(pipeline);
                            shadow_pass.set_vertex_buffer(0, positions.slice(..));
                            cached = true;
                        }
                        if prepared_indices != Some(&gpu_mesh.index_buffer) {
                            shadow_pass.set_index_buffer(
                                gpu_mesh.index_buffer.slice(..),
                                wgpu::IndexFormat::Uint32,
                            );
                            prepared_indices = Some(&gpu_mesh.index_buffer);
                        }
                        shadow_pass.draw_indexed(0..gpu_mesh.index_count, base, 0..1);
                        bound_mesh = None;
                        continue;
                    }
                    if cached {
                        shadow_pass.set_pipeline(&self.shadow_pipeline);
                        cached = false;
                        prepared_indices = None;
                    }
                    if bound_mesh != Some(batch.mesh_id) {
                        shadow_pass.set_vertex_buffer(0, gpu_mesh.vertex_buffer.slice(..));
                        shadow_pass.set_index_buffer(
                            gpu_mesh.index_buffer.slice(..),
                            wgpu::IndexFormat::Uint32,
                        );
                        bound_mesh = Some(batch.mesh_id);
                    }
                    let end = batch.first_instance + batch.instance_count;
                    shadow_pass.draw_indexed(0..gpu_mesh.index_count, 0, batch.first_instance..end);
                }
                if let Some(instances) = depth_instances.as_mut().filter(|i| i.has_draws()) {
                    instances.draw_tile(&mut shadow_pass, &self.shadow_bind_group, dyn_off);
                    shadow_pass.set_pipeline(&self.shadow_pipeline);
                }
            }
            if let Some(instances) = depth_instances {
                let rows = instances.finish();
                self.shadow_cache
                    .as_mut()
                    .unwrap()
                    .upload_depth_rows(&self.queue, rows);
            }
        }

        if let Some(actors) = &mut self.animated {
            actors.prepare(
                &self.device,
                &self.queue,
                self.shadow_cache.as_ref().filter(|_| draw_shadows),
                &self.material_frame,
                self.material_stride as usize,
                &self.gpu_meshes,
                batches,
            );
        }

        // Record both boundaries of the optional visibility pass. The timer
        // also preserves the inclusive scene span for existing consumers.
        #[cfg(target_os = "android")]
        {
            if let Some(actors) = &mut self.animated {
                let grid = coverage::Grid::for_surface(
                    self.surface_config.width,
                    self.surface_config.height,
                    self.active_msaa_samples,
                    self.subpixel_bits,
                )
                .filter(|_| plan.runs(Pass::Visibility));
                if let Some(filter) = actors.coverage(
                    &self.device,
                    &self.camera_buffer,
                    &self.gpu_meshes,
                    batches,
                    grid,
                ) {
                    filter.encode(&mut encoder, timing.as_mut().map(|t| t.visibility()));
                }
            }
        }

        // Pass 2: Main Offscreen Instanced PBR + Optional HDRI Skybox Pass (MSAA 1x or 4x)
        let mut draw_calls = 0u32;
        {
            let (color_view, resolve_target, store_op) = match &self.scene_msaa_view {
                Some(msaa_view) => (
                    msaa_view,
                    Some(&self.scene_color_view),
                    plan.store(Resource::Samples),
                ),
                None => (&self.scene_color_view, None, plan.store(Resource::Color)),
            };
            let mut scene_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("OgreWM Scene PBR RenderPass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: color_view,
                    resolve_target,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(self.clear_color),
                        store: store_op,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        // The compositor reads scene color only. Keep the shadow atlas.
                        store: plan.store(Resource::Depth),
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: timing.as_mut().map(|t| t.render(RenderStage::Scene)),
                occlusion_query_set: None,
            });

            if let Some(actors) = &self.animated {
                actors.draw(
                    &mut scene_pass,
                    &self.material_frame,
                    &self.gpu_meshes,
                    &self.material_bind_group_cache,
                    &self.frame_bind_group,
                    self.material_stride,
                    batches,
                );
                draw_calls += actors.stats()[0];
            }
            if !instances.is_empty() {
                scene_pass.set_vertex_buffer(1, self.instance_buffer.slice(..));
            }
            let frame = &self.material_frame;
            let mut bound_skin: Option<u32> = None;
            let mut bound_material: Option<usize> = None;
            let mut bound_mesh: Option<ogre_core::MeshId> = None;
            // Never read stale pose offsets when shadow preparation was skipped.
            let pose_cache = if draw_shadows {
                self.shadow_cache.as_ref()
            } else {
                None
            };
            let mut bound_pipeline: Option<(usize, bool, bool)> = None;
            // All PBR pipelines use the same explicit pipeline layout.
            // Reuse compatible bindings across draws, including pipeline changes.
            let draw = |pass: &mut wgpu::RenderPass<'_>,
                        index: usize,
                        mode: usize,
                        bound_skin: &mut Option<u32>,
                        bound_material: &mut Option<usize>,
                        bound_mesh: &mut Option<ogre_core::MeshId>,
                        bound_pipeline: &mut Option<(usize, bool, bool)>,
                        draw_calls: &mut u32| {
                let batch = &batches[index];
                if self.animated.as_ref().is_some_and(|a| a.contains(index))
                    || batch.instance_count == 0
                {
                    return;
                }
                let Some(mesh) = self.gpu_meshes.get(&batch.mesh_id.0) else {
                    return;
                };
                if mesh.index_count == 0 {
                    return;
                }

                let skin_slot = (batch.skin_index as usize).min(self.skin_capacity - 1) as u32;
                let skin_off = skin_slot * self.skin_stride as u32;
                if *bound_skin != Some(skin_off) {
                    pass.set_bind_group(0, &self.frame_bind_group, &[skin_off]);
                    *bound_skin = Some(skin_off);
                }
                let slot = frame.batch_slot[index];
                if *bound_material != Some(slot) {
                    let group = &self.material_bind_group_cache[&frame.keys[slot]];
                    let offset = slot as u32 * self.material_stride as u32;
                    pass.set_bind_group(1, group, &[offset]);
                    *bound_material = Some(slot);
                }
                // Masked surfaces must retain discard, including paired geometry.
                let masked = materials
                    .get(batch.material_id.0 as usize)
                    .is_some_and(|mat| matches!(mat.alpha_mode, AlphaMode::Mask { .. }));
                let pose = if mode < 2 && !masked {
                    pose_cache.and_then(|cache| cache.pose(index))
                } else {
                    None
                };
                let bound_pipeline_is_prepared = matches!(*bound_pipeline, Some((_, true, _)));
                let pipeline = (mode, pose.is_some(), masked);
                if *bound_pipeline != Some(pipeline) {
                    let pbr = match pipeline {
                        (side, _, true) => &self.masked_pipelines[side],
                        (side, true, _) => &self.pose_pipelines.as_ref().unwrap()[side],
                        (0, false, _) => &self.pbr_pipeline,
                        (1, false, _) => &self.pbr_double_sided_pipeline,
                        _ => &self.pbr_transparent_pipeline,
                    };
                    pass.set_pipeline(pbr);
                    *bound_pipeline = Some(pipeline);
                }
                // A mesh may appear with different skin slots in the same frame.
                if let Some(slice) = pose {
                    pass.set_vertex_buffer(0, slice);
                } else if *bound_mesh != Some(batch.mesh_id) || bound_pipeline_is_prepared {
                    pass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
                }
                if *bound_mesh != Some(batch.mesh_id) {
                    pass.set_index_buffer(mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                    *bound_mesh = Some(batch.mesh_id);
                }
                let end = batch.first_instance + batch.instance_count;
                pass.draw_indexed(0..mesh.index_count, 0, batch.first_instance..end);
                *draw_calls += 1;
            };
            for &index in &frame.opaque {
                draw(
                    &mut scene_pass,
                    index,
                    0,
                    &mut bound_skin,
                    &mut bound_material,
                    &mut bound_mesh,
                    &mut bound_pipeline,
                    &mut draw_calls,
                );
            }
            for &index in &frame.double_sided {
                draw(
                    &mut scene_pass,
                    index,
                    1,
                    &mut bound_skin,
                    &mut bound_material,
                    &mut bound_mesh,
                    &mut bound_pipeline,
                    &mut draw_calls,
                );
            }
            // 2b. HDRI Skybox Pass (depth LessEqual at z = 1.0, drawn after opaque and before transparent)
            if self.compositor.skybox_enabled {
                scene_pass.set_pipeline(&self.skybox_pipeline);
                scene_pass.set_bind_group(0, &self.frame_bind_group, &[0]);
                scene_pass.draw(0..3, 0..1);
                draw_calls += 1;
                // The opaque draw may have bound a prepared pose stream. Even
                // the same mesh needs ordinary vertices for transparency.
                bound_mesh = None;
                bound_pipeline = None;
                bound_skin = Some(0);
            }
            for &(index, _) in &frame.transparent {
                draw(
                    &mut scene_pass,
                    index,
                    2,
                    &mut bound_skin,
                    &mut bound_material,
                    &mut bound_mesh,
                    &mut bound_pipeline,
                    &mut draw_calls,
                );
            }
            // 2c. World-Space Debug Draw LineList overlay (depth-tested)
            if debug_vertex_count >= 2 {
                scene_pass.set_pipeline(&self.debug_pipeline);
                scene_pass.set_bind_group(0, &self.frame_bind_group, &[0]);
                scene_pass.set_vertex_buffer(0, self.debug_vertex_buffer.slice(..));
                scene_pass.draw(0..debug_vertex_count, 0..1);
                draw_calls += 1;
            }
        }

        // Pass 2.5: Multi-Stage Dual Kawase Bloom Pyramid (half-res + quarter-res HDR)
        if plan.runs(Pass::Bloom) {
            self.bloom.encode_timed(
                &mut encoder,
                timing.as_mut().map(|t| t.render(RenderStage::Bloom)),
            );
        }

        if let Some(frame) = self.vulkan.as_deref_mut() {
            frame.belt.finish();
            // With early fence sampling we can submit the whole frame once.
            // Stock wgpu still submits the scene before blocking on acquisition.
            if !combined {
                self.queue.submit([encoder.finish()]);
                frame.belt.recall();
                encoder = self
                    .device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("OgreWM Vulkan compositor"),
                    });
            }
            #[cfg(target_os = "android")]
            let driver_start = automatic.then(std::time::Instant::now);
            if plan.runs(Pass::Present) {
                #[cfg(target_os = "android")]
                let image = if acquiring_early {
                    let result = self
                        .acquisition
                        .as_mut()
                        .expect("active image request")
                        .finish();
                    self.paced_frames = self.paced_frames.saturating_add(1);
                    resolve_image(&self.surface, &self.device, &self.surface_config, result)
                } else {
                    acquire_image(&self.surface, &self.device, &self.surface_config, true)
                };
                #[cfg(not(target_os = "android"))]
                let image = acquire_image(&self.surface, &self.device, &self.surface_config, true);
                output = Some(match image {
                    Ok(Some(image)) => image,
                    failure => {
                        // The upload mirrors already describe these writes. Even
                        // without a display image they must reach the GPU once.
                        if combined {
                            self.queue.submit([encoder.finish()]);
                            frame.belt.recall();
                        } else if matches!(mode, Some("overlap" | "adaptive")) {
                            // No compositor will follow this scene. Run the deferred
                            // cleanup now, including on a lost or outdated surface.
                            self.device.poll(wgpu::Maintain::Poll);
                        }
                        failure?;
                        return Ok(FrameRenderStats::default());
                    }
                });
                #[cfg(target_os = "android")]
                if let Some(start) = driver_start {
                    let exposed_us = start.elapsed().as_micros() as u64;
                    let driver_us = if !acquiring_early {
                        exposed_us
                    } else {
                        self.acquisition
                            .as_ref()
                            .expect("completed request")
                            .driver_us
                    };
                    self.schedule.complete(driver_us, exposed_us);
                }
            }
        }
        let capture = self.vulkan.as_ref().and_then(|f| f.capture.as_ref());
        let display_view;
        let swapchain_view = if let Some(copy) = capture {
            &copy.view
        } else {
            display_view = output
                .as_ref()
                .expect("display image acquired")
                .texture
                .create_view(&Default::default());
            &display_view
        };

        // Pass 3: Compositor Post-Process (Bloom + FXAA + ACES Tone Mapping) -> Swapchain
        {
            let mut post_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("OgreWM Compositor PostProcess Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: swapchain_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: plan.store(Resource::Output),
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: timing.as_mut().map(|t| t.render(RenderStage::Post)),
                occlusion_query_set: None,
            });
            post_pass.set_pipeline(&self.post_pipeline);
            post_pass.set_bind_group(0, &self.post_bind_group, &[]);
            post_pass.draw(0..3, 0..1);
        }

        if let Some(timing) = timing.as_ref() {
            timing.resolve(&mut encoder);
        }
        if let Some(copy) = capture {
            copy.copy(&mut encoder);
        }
        self.queue.submit([encoder.finish()]);
        if let Some(frame) = self.vulkan.as_deref_mut().filter(|_| combined) {
            frame.belt.recall();
        }
        #[cfg(target_os = "android")]
        if automatic {
            self.schedule.submitted(|done| {
                self.queue.on_submitted_work_done(move || {
                    done.store(true, std::sync::atomic::Ordering::Relaxed);
                });
            });
        }
        if let Some(timing) = timing {
            timing.submitted();
        }
        if let Some(image) = output {
            image.present();
        }

        Ok(FrameRenderStats {
            draw_calls,
            instance_count: instances.len() as u32,
            culled_entities: scene.last_culling_stats().culled_entities as u32,
            debug_line_count: debug_vertex_count / 2,
        })
    }
}

fn acquire_image(
    surface: &wgpu::Surface<'_>,
    device: &wgpu::Device,
    config: &wgpu::SurfaceConfiguration,
    retry_timeout: bool,
) -> Result<Option<wgpu::SurfaceTexture>, RenderError> {
    let result = if retry_timeout {
        vulkan::acquire(|| surface.get_current_texture())
    } else {
        surface.get_current_texture()
    };
    resolve_image(surface, device, config, result)
}

fn resolve_image(
    surface: &wgpu::Surface<'_>,
    device: &wgpu::Device,
    config: &wgpu::SurfaceConfiguration,
    result: Result<wgpu::SurfaceTexture, wgpu::SurfaceError>,
) -> Result<Option<wgpu::SurfaceTexture>, RenderError> {
    match result {
        Ok(image) => Ok(Some(image)),
        Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
            surface.configure(device, config);
            Ok(None)
        }
        Err(err) => Err(RenderError::SurfaceError(err.to_string())),
    }
}

struct ScenePipelines {
    animated: Option<animated::Animated>,
    pbr_pipeline: wgpu::RenderPipeline,
    masked_pipelines: [wgpu::RenderPipeline; 2],
    pose_pipelines: Option<[wgpu::RenderPipeline; 2]>,
    pbr_double_sided_pipeline: wgpu::RenderPipeline,
    pbr_transparent_pipeline: wgpu::RenderPipeline,
    skybox_pipeline: wgpu::RenderPipeline,
    debug_pipeline: wgpu::RenderPipeline,
}

pub(crate) fn supports_msaa4(
    adapter: &wgpu::Adapter,
    backend: BackendKind,
    color_format: wgpu::TextureFormat,
) -> bool {
    if backend == BackendKind::WebGl2 {
        return false;
    }
    let color_ok = adapter
        .get_texture_format_features(color_format)
        .flags
        .contains(wgpu::TextureFormatFeatureFlags::MULTISAMPLE_X4);
    let depth_ok = adapter
        .get_texture_format_features(DEPTH_FORMAT)
        .flags
        .contains(wgpu::TextureFormatFeatureFlags::MULTISAMPLE_X4);
    color_ok && depth_ok
}

pub(crate) fn create_skybox_pipeline(
    device: &wgpu::Device,
    frame_bind_group_layout: &wgpu::BindGroupLayout,
    scene_color_format: wgpu::TextureFormat,
    sample_count: u32,
) -> wgpu::RenderPipeline {
    let skybox_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("OgreWM Skybox Shader"),
        source: wgpu::ShaderSource::Wgsl(SKYBOX_WGSL_SOURCE.into()),
    });
    let skybox_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("OgreWM Skybox PipelineLayout"),
        bind_group_layouts: &[frame_bind_group_layout],
        push_constant_ranges: &[],
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("OgreWM HDRI Skybox Pipeline"),
        layout: Some(&skybox_layout),
        vertex: wgpu::VertexState {
            module: &skybox_shader,
            entry_point: Some("vs_skybox"),
            buffers: &[],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &skybox_shader,
            entry_point: Some("fs_skybox"),
            targets: &[Some(wgpu::ColorTargetState {
                format: scene_color_format,
                blend: Some(wgpu::BlendState::REPLACE),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: false,
            depth_compare: wgpu::CompareFunction::LessEqual,
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: sample_count,
            ..Default::default()
        },
        multiview: None,
        cache: None,
    })
}

fn create_scene_pipelines(
    device: &wgpu::Device,
    frame_bind_group_layout: &wgpu::BindGroupLayout,
    material_bind_group_layout: &wgpu::BindGroupLayout,
    scene_color_format: wgpu::TextureFormat,
    sample_count: u32,
    has_shadow_cache: bool,
) -> ScenePipelines {
    let (vertex_layout, instance_layout) = stream_layouts();
    let animated = has_shadow_cache.then(|| {
        animated::Animated::new(
            device,
            frame_bind_group_layout,
            material_bind_group_layout,
            scene_color_format,
            sample_count,
        )
    });
    let pbr_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("OgreWM PBR Shader"),
        source: wgpu::ShaderSource::Wgsl(PBR_WGSL_SOURCE.into()),
    });
    let pbr_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("OgreWM PBR PipelineLayout"),
        bind_group_layouts: &[frame_bind_group_layout, material_bind_group_layout],
        push_constant_ranges: &[],
    });
    let pose_attributes = wgpu::vertex_attr_array![
        0=>Float32x4, 1=>Float32x3, 2=>Float32x2, 9=>Float32x3
    ];
    let pose_layout = wgpu::VertexBufferLayout {
        array_stride: shadow_cache::POSE_STRIDE,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &pose_attributes,
    };
    let multisample = wgpu::MultisampleState {
        count: sample_count,
        ..Default::default()
    };
    let make_pbr = |label, prepared: bool, cull_mode, transparent: bool, masked: bool| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(&pbr_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &pbr_shader,
                entry_point: Some(if prepared {
                    "vs_prepared_pose"
                } else {
                    "vs_main"
                }),
                buffers: &[
                    if prepared {
                        pose_layout.clone()
                    } else {
                        vertex_layout.clone()
                    },
                    instance_layout.clone(),
                ],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &pbr_shader,
                entry_point: Some(if masked { "fs_main" } else { "fs_unmasked" }),
                targets: &[Some(wgpu::ColorTargetState {
                    format: scene_color_format,
                    blend: Some(if transparent {
                        wgpu::BlendState::ALPHA_BLENDING
                    } else {
                        wgpu::BlendState::REPLACE
                    }),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: !transparent,
                depth_compare: wgpu::CompareFunction::Less,
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample,
            multiview: None,
            cache: None,
        })
    };

    let back = Some(wgpu::Face::Back);
    let pbr_pipeline = make_pbr("OgreWM PBR Opaque Pipeline", false, back, false, false);
    let pbr_double_sided_pipeline = make_pbr(
        "OgreWM PBR Double-Sided Pipeline",
        false,
        None,
        false,
        false,
    );
    let pbr_transparent_pipeline =
        make_pbr("OgreWM PBR Transparent Pipeline", false, None, true, false);
    let pose_pipelines = has_shadow_cache.then(|| {
        [
            make_pbr("OgreWM PBR Reused Pose", true, back, false, false),
            make_pbr(
                "OgreWM PBR Reused Double-Sided Pose",
                true,
                None,
                false,
                false,
            ),
        ]
    });
    let masked_pipelines = [
        make_pbr("OgreWM PBR Mask", false, back, false, true),
        make_pbr("OgreWM PBR Double-Sided Mask", false, None, false, true),
    ];

    let skybox_pipeline = create_skybox_pipeline(
        device,
        frame_bind_group_layout,
        scene_color_format,
        sample_count,
    );

    let debug_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("OgreWM Debug Line Shader"),
        source: wgpu::ShaderSource::Wgsl(DEBUG_WGSL_SOURCE.into()),
    });
    let debug_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("OgreWM Debug PipelineLayout"),
        bind_group_layouts: &[frame_bind_group_layout],
        push_constant_ranges: &[],
    });
    let debug_vertex_layout = wgpu::VertexBufferLayout {
        array_stride: size_of::<DebugVertex>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &[
            wgpu::VertexAttribute {
                offset: 0,
                shader_location: 0,
                format: wgpu::VertexFormat::Float32x3,
            },
            wgpu::VertexAttribute {
                offset: 12,
                shader_location: 1,
                format: wgpu::VertexFormat::Float32x3,
            },
        ],
    };
    let debug_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("OgreWM Debug Line Pipeline"),
        layout: Some(&debug_pipeline_layout),
        vertex: wgpu::VertexState {
            module: &debug_shader,
            entry_point: Some("vs_debug"),
            buffers: &[debug_vertex_layout],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &debug_shader,
            entry_point: Some("fs_debug"),
            targets: &[Some(wgpu::ColorTargetState {
                format: scene_color_format,
                blend: Some(wgpu::BlendState::REPLACE),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::LineList,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: false,
            depth_compare: wgpu::CompareFunction::LessEqual,
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample,
        multiview: None,
        cache: None,
    });

    ScenePipelines {
        animated,
        pbr_pipeline,
        masked_pipelines,
        pose_pipelines,
        pbr_double_sided_pipeline,
        pbr_transparent_pipeline,
        skybox_pipeline,
        debug_pipeline,
    }
}

/// Multi-stage Dual Kawase Bloom pyramid (half-res + quarter-res HDR downsample & tent upsample).
pub(crate) struct KawaseBloom {
    format: wgpu::TextureFormat,
    bind_group_layout: wgpu::BindGroupLayout,
    prefilter_pipeline: wgpu::RenderPipeline,
    downsample_pipeline: wgpu::RenderPipeline,
    upsample_pipeline: wgpu::RenderPipeline,
    targets: BloomTargets,
}

struct BloomTargets {
    #[cfg(any(target_os = "android", all(test, not(target_arch = "wasm32"))))]
    packed: bool,
    half: wgpu::TextureView,
    quarter: wgpu::TextureView,
    groups: [wgpu::BindGroup; 3],
}

// Prefer a single HDR allocation on Android Vulkan. The two passes that
// sample one level while writing another require non-overlapping views.
// Keep separate images for GLES and for 1x1 half targets with no second mip.
fn bloom_views(
    device: &wgpu::Device,
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
    packed: bool,
) -> (wgpu::TextureView, wgpu::TextureView) {
    if packed {
        let pyramid = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("OgreWM Bloom HDR Pyramid"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 2,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let level = |base_mip_level| {
            pyramid.create_view(&wgpu::TextureViewDescriptor {
                base_mip_level,
                mip_level_count: Some(1),
                ..Default::default()
            })
        };
        (level(0), level(1))
    } else {
        (
            create_scene_color_texture(device, width, height, format).1,
            create_scene_color_texture(device, (width / 2).max(1), (height / 2).max(1), format).1,
        )
    }
}

impl KawaseBloom {
    pub(crate) fn new(
        device: &wgpu::Device,
        _queue: &wgpu::Queue,
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
        scene_view: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
    ) -> Self {
        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("OgreWM Kawase Bloom BindGroupLayout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: NonZeroU64::new(size_of::<BloomUniform>() as u64),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("OgreWM Kawase Bloom Shader"),
            source: wgpu::ShaderSource::Wgsl(BLOOM_WGSL_SOURCE.into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("OgreWM Kawase Bloom PipelineLayout"),
            bind_group_layouts: &[&bind_group_layout],
            push_constant_ranges: &[],
        });
        let make = |label, entry, blend| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_fullscreen"),
                    buffers: &[],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview: None,
                cache: None,
            })
        };
        let additive = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent::REPLACE,
        };
        let prefilter_pipeline = make("OgreWM Bloom Prefilter", "fs_bloom_prefilter", None);
        let downsample_pipeline = make("OgreWM Bloom Downsample", "fs_bloom_downsample", None);
        let upsample_pipeline = make("OgreWM Bloom Upsample", "fs_bloom_upsample", Some(additive));

        let targets = Self::build_targets(
            device,
            [width, height],
            cfg!(target_os = "android"),
            format,
            &bind_group_layout,
            scene_view,
            sampler,
        );
        Self {
            format,
            bind_group_layout,
            prefilter_pipeline,
            downsample_pipeline,
            upsample_pipeline,
            targets,
        }
    }

    fn build_targets(
        device: &wgpu::Device,
        [width, height]: [u32; 2],
        allow_chain: bool,
        format: wgpu::TextureFormat,
        layout: &wgpu::BindGroupLayout,
        scene_view: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
    ) -> BloomTargets {
        let w0 = (width / 2).max(1);
        let h0 = (height / 2).max(1);
        let w1 = (w0 / 2).max(1);
        let h1 = (h0 / 2).max(1);
        let packed = allow_chain && w0.max(h0) > 1 && format == wgpu::TextureFormat::Rgba16Float;
        let (half, quarter) = bloom_views(device, w0, h0, format, packed);

        let uniforms = [
            BloomUniform {
                params: [
                    1.0 / width.max(1) as f32,
                    1.0 / height.max(1) as f32,
                    0.75,
                    1.5,
                ],
            },
            BloomUniform {
                params: [1.0 / w0 as f32, 1.0 / h0 as f32, 0.0, 1.5],
            },
            BloomUniform {
                params: [1.0 / w1 as f32, 1.0 / h1 as f32, 0.0, 1.25],
            },
        ];
        // All three filter constants are fixed until the next resize. A
        // single mapped allocation avoids three queue uploads. Bind only
        // one aligned record per pass to preserve the public shader ABI.
        let size = size_of::<BloomUniform>() as u64;
        let stride = align_up(
            size,
            device.limits().min_uniform_buffer_offset_alignment as u64,
        );
        let constants = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("OgreWM Bloom Uniforms"),
            size: 2 * stride + size,
            usage: wgpu::BufferUsages::UNIFORM,
            mapped_at_creation: true,
        });
        {
            let mut bytes = constants.slice(..).get_mapped_range_mut();
            for (dst, record) in bytes.chunks_mut(stride as usize).zip(&uniforms) {
                dst[..size as usize].copy_from_slice(bytemuck::bytes_of(record));
            }
        }
        constants.unmap();

        let make_bg = |offset, view: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("OgreWM Kawase Bloom BindGroup"),
                layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer: &constants,
                            offset,
                            size: NonZeroU64::new(size),
                        }),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(sampler),
                    },
                ],
            })
        };
        let groups = [
            make_bg(0, scene_view),
            make_bg(stride, &half),
            make_bg(2 * stride, &quarter),
        ];
        BloomTargets {
            #[cfg(any(target_os = "android", all(test, not(target_arch = "wasm32"))))]
            packed,
            half,
            quarter,
            groups,
        }
    }

    pub(crate) fn resize(
        &mut self,
        device: &wgpu::Device,
        _queue: &wgpu::Queue,
        width: u32,
        height: u32,
        scene_view: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
    ) {
        self.targets = Self::build_targets(
            device,
            [width, height],
            cfg!(target_os = "android"),
            self.format,
            &self.bind_group_layout,
            scene_view,
            sampler,
        );
    }

    #[cfg(any(target_os = "android", all(test, not(target_arch = "wasm32"))))]
    pub(crate) fn uses_mip_chain(&self) -> bool {
        self.targets.packed
    }

    pub(crate) fn view(&self) -> &wgpu::TextureView {
        &self.targets.half
    }

    pub(crate) fn encode(&self, encoder: &mut wgpu::CommandEncoder) {
        self.encode_timed(encoder, None);
    }

    fn encode_timed(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        timing: Option<wgpu::RenderPassTimestampWrites<'_>>,
    ) {
        let passes: [(
            &str,
            &wgpu::TextureView,
            &wgpu::RenderPipeline,
            &wgpu::BindGroup,
            wgpu::LoadOp<wgpu::Color>,
        ); 3] = [
            (
                "OgreWM Bloom Prefilter",
                &self.targets.half,
                &self.prefilter_pipeline,
                &self.targets.groups[0],
                wgpu::LoadOp::Clear(wgpu::Color::BLACK),
            ),
            (
                "OgreWM Bloom Downsample",
                &self.targets.quarter,
                &self.downsample_pipeline,
                &self.targets.groups[1],
                wgpu::LoadOp::Clear(wgpu::Color::BLACK),
            ),
            (
                "OgreWM Bloom Upsample",
                &self.targets.half,
                &self.upsample_pipeline,
                &self.targets.groups[2],
                // The tent filter adds to the prefilter result. Its tiles
                // must survive the intervening quarter-resolution pass.
                wgpu::LoadOp::Load,
            ),
        ];
        // One contiguous span covers all three passes, including transitions.
        for (index, (label, target, pipeline, bg, load)) in passes.into_iter().enumerate() {
            let stamps = timing.as_ref().and_then(|t| match index {
                0 => Some(wgpu::RenderPassTimestampWrites {
                    query_set: t.query_set,
                    beginning_of_pass_write_index: t.beginning_of_pass_write_index,
                    end_of_pass_write_index: None,
                }),
                2 => Some(wgpu::RenderPassTimestampWrites {
                    query_set: t.query_set,
                    beginning_of_pass_write_index: None,
                    end_of_pass_write_index: t.end_of_pass_write_index,
                }),
                _ => None,
            });
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(label),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: stamps,
                occlusion_query_set: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, bg, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}

#[test]
#[cfg(not(target_arch = "wasm32"))]
fn bloom_mip_views_preserve_odd_extents_and_do_not_overlap() {
    use crate::{RenderConfig, WgpuContext};
    let Ok(ctx) = pollster::block_on(WgpuContext::initialize(&RenderConfig::default(), None))
    else {
        assert!(std::env::var_os("OGRE_REQUIRE_GPU_TESTS").is_none());
        return;
    };
    let device = &ctx.device;
    let format = wgpu::TextureFormat::Rgba16Float;
    let sampler = device.create_sampler(&Default::default());
    let (_, scene) = create_scene_color_texture(device, 1280, 720, format);
    let mut bloom = KawaseBloom::new(device, &ctx.queue, 1280, 720, format, &scene, &sampler);
    device.push_error_scope(wgpu::ErrorFilter::Validation);
    for (width, height, allow_chain, expected) in [
        (1280, 720, true, true),
        (77, 41, true, true),
        (1, 18, true, true),
        (1, 1, true, false),
        (1280, 720, false, false),
    ] {
        let (_, scene) = create_scene_color_texture(device, width, height, format);
        bloom.targets = KawaseBloom::build_targets(
            device,
            [width, height],
            allow_chain,
            format,
            &bloom.bind_group_layout,
            &scene,
            &sampler,
        );
        assert_eq!(bloom.uses_mip_chain(), expected);
        let mut encoder = device.create_command_encoder(&Default::default());
        bloom.encode(&mut encoder);
        ctx.queue.submit([encoder.finish()]);
    }
    device.poll(wgpu::Maintain::Wait);
    if let Some(error) = pollster::block_on(device.pop_error_scope()) {
        panic!("Invalid bloom pass: {error}");
    }
}

fn create_scene_color_texture(
    device: &wgpu::Device,
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("OgreWM Scene HDR Color Target"),
        size: wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    (texture, view)
}

fn create_msaa_color_texture(
    device: &wgpu::Device,
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
    sample_count: u32,
) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("OgreWM Scene MSAA Color Target"),
        size: wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    (texture, view)
}

fn create_depth_texture(
    device: &wgpu::Device,
    width: u32,
    height: u32,
    sample_count: u32,
) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("OgreWM Depth Texture"),
        size: wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count,
        dimension: wgpu::TextureDimension::D2,
        format: DEPTH_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    (texture, view)
}

fn create_shadow_texture(device: &wgpu::Device) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("OgreWM 3-Cascade CSM Shadow Atlas"),
        size: wgpu::Extent3d {
            width: SHADOW_ATLAS_WIDTH,
            height: SHADOW_ATLAS_HEIGHT,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: SHADOW_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    (texture, view)
}

fn create_material_buffer(device: &wgpu::Device, stride: u64, capacity: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("OgreWM Dynamic Material Uniforms"),
        size: stride * (capacity as u64),
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn create_instance_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("OgreWM Instance Transform Buffer"),
        size: (size_of::<StreamInstance>() * capacity) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn create_debug_vertex_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("OgreWM Debug Line Vertex Buffer"),
        size: (size_of::<DebugVertex>() * capacity) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn create_shadow_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    shadow_cascade_buffer: &wgpu::Buffer,
    skin_buffer: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("OgreWM Shadow BindGroup"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: shadow_cascade_buffer,
                    offset: 0,
                    size: NonZeroU64::new(size_of::<ShadowCascadeUniform>() as u64),
                }),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: skin_buffer,
                    offset: 0,
                    size: NonZeroU64::new(size_of::<SkinUniform>() as u64),
                }),
            },
        ],
    })
}

#[allow(clippy::too_many_arguments)]
fn create_frame_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    camera_buffer: &wgpu::Buffer,
    light_buffer: &wgpu::Buffer,
    shadow_view: &wgpu::TextureView,
    shadow_sampler: &wgpu::Sampler,
    skin_buffer: &wgpu::Buffer,
    ibl: &GpuIblResources,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("OgreWM Frame BindGroup"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: camera_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: light_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(shadow_view),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::Sampler(shadow_sampler),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: skin_buffer,
                    offset: 0,
                    size: NonZeroU64::new(size_of::<SkinUniform>() as u64),
                }),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: wgpu::BindingResource::TextureView(&ibl.env_view),
            },
            wgpu::BindGroupEntry {
                binding: 6,
                resource: wgpu::BindingResource::TextureView(&ibl.brdf_view),
            },
            wgpu::BindGroupEntry {
                binding: 7,
                resource: wgpu::BindingResource::Sampler(&ibl.sampler),
            },
        ],
    })
}

fn create_post_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniform_buffer: &wgpu::Buffer,
    scene_view: &wgpu::TextureView,
    sampler: &wgpu::Sampler,
    bloom_view: &wgpu::TextureView,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("OgreWM PostProcess BindGroup"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(scene_view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(bloom_view),
            },
        ],
    })
}

// Match sample_csm_shadow_pcf, including both tiles in the 15% overlap.
// The last cascade is also sampled beyond the last nominal split.
fn shadow_overlaps(
    depth: f32,
    extent: [f32; 2],
    tile: usize,
    splits: &[f32; SHADOW_CASCADE_COUNT],
) -> bool {
    (tile == 0 || depth + extent[1] >= splits[tile - 1] * 0.85)
        && (tile + 1 == SHADOW_CASCADE_COUNT || depth - extent[0] <= splits[tile])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::renderer::WgpuContext;

    #[test]
    fn shadow_bounds_include_blend_regions_and_keep_the_last_tile_open() {
        let tiles = |z| [0, 1, 2].map(|i| shadow_overlaps(z, [1.0, 2.0], i, &[8.0, 22.0, 55.0]));
        assert_eq!(tiles(4.0), [true, false, false]);
        assert_eq!(tiles(5.0), [true, true, false]);
        assert_eq!(tiles(9.0), [true, true, false]);
        assert_eq!(tiles(10.0), [false, true, false]);
        assert_eq!(tiles(17.0), [false, true, true]);
        assert_eq!(tiles(60.0), [false, false, true]);
    }

    fn batch(id: u32, first: u32) -> InstancedBatch {
        InstancedBatch {
            mesh_id: ogre_core::MeshId(first),
            material_id: ogre_core::MaterialId(id),
            skin_index: 0,
            cast_shadows: true,
            first_instance: first,
            instance_count: 1,
        }
    }

    #[test]
    fn material_slots_reuse_offsets_and_upload_only_changed_uniforms() {
        let mut frame = MaterialFrame::default();
        let mut materials = vec![PbrMaterial::default(); 3];
        let batches = [batch(0, 0), batch(1, 1), batch(0, 2), batch(2, 3)];
        let eye = ogre_core::Vec3::ZERO;
        let size = size_of::<MaterialUniform>();
        let stride = align_up(size as u64, 256) as usize;
        assert_eq!(
            frame.prepare(&batches, &materials, &[], eye, stride),
            0..stride * 2 + size
        );
        assert_eq!(frame.batch_slot, [0, 1, 0, 2]);
        assert_eq!(frame.keys.len(), 3);
        assert!(frame
            .prepare(&batches, &materials, &[], eye, stride)
            .is_empty());
        materials[1].roughness = 0.25;
        assert_eq!(
            frame.prepare(&batches, &materials, &[], eye, stride),
            stride..stride + size
        );
        materials[1].base_color_texture = Some(2);
        assert_eq!(
            frame.prepare(&batches, &materials, &[], eye, stride),
            stride..stride + size
        );
        // Changing only the texture handle preserves uniform contents but
        // must select the new texture's bind group on the next draw.
        materials[1].base_color_texture = Some(5);
        assert!(frame
            .prepare(&batches, &materials, &[], eye, stride)
            .is_empty());
        assert_eq!(frame.keys[1].0, Some(5));

        // Replacing the GPU buffer invalidates the shadow copy.
        frame.uniforms.clear();
        assert_eq!(
            frame.prepare(&batches, &materials, &[], eye, stride),
            0..stride * 2 + size
        );
        assert!(frame.prepare(&[], &materials, &[], eye, stride).is_empty());
        assert!(frame.batch_slot.is_empty() && frame.opaque.is_empty());
    }

    #[test]
    fn tint_regions_preserve_texture_flags_and_invalidate_only_their_uniform() {
        let mut frame = MaterialFrame::default();
        let mut materials = vec![PbrMaterial::default(); 2];
        let batches = [batch(0, 0), batch(1, 1)];
        let eye = ogre_core::Vec3::ZERO;
        let size = size_of::<MaterialUniform>();
        let stride = align_up(size as u64, 256) as usize;
        let _ = frame.prepare(&batches, &materials, &[], eye, stride);
        let mut regions = [[0.; 4]; 4];
        for cutoff in [0., 0.5] {
            regions[3] = [0.8, 0.9, 1., cutoff];
            materials[1].regions = Some(regions);
            assert_eq!(
                frame.prepare(&batches, &materials, &[], eye, stride),
                stride..stride + size
            );
            let data: MaterialUniform =
                bytemuck::pod_read_unaligned(&frame.uniforms[stride..stride + size]);
            assert_eq!(
                data.clearcoat_params[3],
                64. + material_fallback_mask(&materials[1])
            );
            assert_eq!(data.regions, regions);
            assert!(frame
                .prepare(&batches, &materials, &[], eye, stride)
                .is_empty());
        }
    }

    #[test]
    fn material_slots_preserve_draw_order_and_share_fallback_handles() {
        let mut frame = MaterialFrame::default();
        let mut materials = vec![PbrMaterial::default(); 2];
        materials[0].double_sided = true;
        materials[1].alpha_mode = AlphaMode::Blend;
        let batches = [
            batch(1, 0),
            batch(0, 1),
            batch(u32::MAX, 2),
            batch(1, 3),
            batch(100, 4),
        ];
        let mut instances = vec![InstanceData::from_cols_array_2d([[0.0; 4]; 4]); 5];
        instances[0].model_col3[0] = 1.0;
        instances[3].model_col3[1] = 2.0;
        let stride = align_up(size_of::<MaterialUniform>() as u64, 256) as usize;
        let _ = frame.prepare(
            &batches,
            &materials,
            &instances,
            ogre_core::Vec3::ZERO,
            stride,
        );
        assert_eq!(frame.batch_slot, [0, 1, 2, 0, 2]);
        assert_eq!(frame.opaque, [2, 4]);
        assert_eq!(frame.double_sided, [1]);
        assert_eq!(frame.transparent, [(3, 4.0), (0, 1.0)]);
    }

    #[test]
    fn material_fallbacks_preserve_normal_scale_and_optional_maps() {
        let mut material = PbrMaterial {
            normal_scale: 0.0,
            ..Default::default()
        };
        assert_eq!(material_fallback_mask(&material), 15.0);
        material.normal_scale = 1.0;
        assert_eq!(material_fallback_mask(&material), 45.0);
        material.normal_scale = 0.0;
        material.normal_texture = Some(0);
        assert_eq!(material_fallback_mask(&material), 13.0);
        material.occlusion_texture = Some(1);
        assert_eq!(material_fallback_mask(&material), 9.0);
        material.occlusion_texture = None;
        material.metallic_roughness_texture = Some(2);
        assert_eq!(material_fallback_mask(&material), 9.0);
        material.base_color_texture = Some(3);
        assert_eq!(material_fallback_mask(&material), 8.0);
        material.emissive_texture = Some(4);
        assert_eq!(material_fallback_mask(&material), 0.0);
        material.emissive_texture = material.base_color_texture;
        assert_eq!(material_fallback_mask(&material), 16.0);
    }

    #[test]
    fn mip_filter_preserves_linear_alpha_and_odd_edges() {
        let bw = [0, 0, 0, 0, 255, 255, 255, 255];
        assert_eq!(mip_rgba8(&bw, 1, 2, true), [188, 188, 188, 128]);
        assert_eq!(mip_rgba8(&bw, 2, 1, false), [128; 4]);
        let mut odd = [0; 3 * 3 * 4];
        odd[32..].fill(255);
        assert_eq!(mip_rgba8(&odd, 3, 3, false), [28; 4]);
    }

    #[test]
    fn aligns_uniform_strides_to_256_bytes() {
        assert_eq!(align_up(64, 256), 256);
        assert_eq!(align_up(256, 256), 256);
        assert_eq!(align_up(257, 256), 512);
    }

    #[test]
    fn compiles_all_wgsl_shaders_on_real_gpu_device() {
        let cfg = RenderConfig::default();
        let ctx = match pollster::block_on(WgpuContext::initialize(&cfg, None)) {
            Ok(c) => c,
            Err(err) => {
                if std::env::var_os("OGRE_REQUIRE_GPU_TESTS").is_some() {
                    panic!("OGRE_REQUIRE_GPU_TESTS=1 set, but GPU init failed: {err}");
                }
                return;
            }
        };
        let info = ctx.adapter.get_info();
        eprintln!(
            "[ogre-render WGSL] adapter='{}' backend={:?} device_type={:?}",
            info.name, info.backend, info.device_type
        );

        ctx.device.push_error_scope(wgpu::ErrorFilter::Validation);

        let shadow_mod = ctx
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Validate Shadow WGSL"),
                source: wgpu::ShaderSource::Wgsl(SHADOW_WGSL_SOURCE.into()),
            });
        let pbr_mod = ctx
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Validate PBR WGSL"),
                source: wgpu::ShaderSource::Wgsl(PBR_WGSL_SOURCE.into()),
            });
        let post_mod = ctx
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Validate PostProcess WGSL"),
                source: wgpu::ShaderSource::Wgsl(POSTPROCESS_WGSL_SOURCE.into()),
            });
        let debug_mod = ctx
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Validate Debug WGSL"),
                source: wgpu::ShaderSource::Wgsl(DEBUG_WGSL_SOURCE.into()),
            });
        let skybox_mod = ctx
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Validate Skybox WGSL"),
                source: wgpu::ShaderSource::Wgsl(SKYBOX_WGSL_SOURCE.into()),
            });
        let bloom_mod = ctx
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Validate Kawase Bloom WGSL"),
                source: wgpu::ShaderSource::Wgsl(BLOOM_WGSL_SOURCE.into()),
            });

        let compute = ctx
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Validate shared shadow poses"),
                source: wgpu::ShaderSource::Wgsl(
                    format!(
                        "{}\n{}",
                        PBR_WGSL_SOURCE,
                        include_str!("shaders/pre_skin.wgsl")
                    )
                    .into(),
                ),
            });
        let animated = ctx
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Validate animated instancing"),
                source: wgpu::ShaderSource::Wgsl(
                    format!(
                        "{}\n{}",
                        PBR_WGSL_SOURCE,
                        include_str!("shaders/animated.wgsl")
                    )
                    .into(),
                ),
            });
        let _ = (
            shadow_mod, pbr_mod, post_mod, debug_mod, skybox_mod, bloom_mod, compute, animated,
        );
        let validation_err = pollster::block_on(ctx.device.pop_error_scope());
        assert!(
            validation_err.is_none(),
            "WGSL shader validation error on GPU: {validation_err:?}"
        );
    }

    #[test]
    fn gpu_texture_handles_truncated_and_oversized_inputs_without_validation_error() {
        let cfg = RenderConfig::default();
        let ctx = match pollster::block_on(WgpuContext::initialize(&cfg, None)) {
            Ok(c) => c,
            Err(err) => {
                if std::env::var_os("OGRE_REQUIRE_GPU_TESTS").is_some() {
                    panic!("OGRE_REQUIRE_GPU_TESTS=1 set, but GPU init failed: {err}");
                }
                return;
            }
        };

        ctx.device.push_error_scope(wgpu::ErrorFilter::Validation);
        // Oversized dimensions exceeding max_texture_dimension_2d + truncated payload
        let bad_rgba = TextureData {
            name: "OversizedBad".to_string(),
            width: 100_000,
            height: 100_000,
            format: TextureFormat::Rgba8UnormSrgb,
            bytes: vec![255, 0, 0, 255],
        };
        let _t1 = GpuTexture::from_texture_data(&ctx.device, &ctx.queue, &bad_rgba);
        // Unsupported KTX2 supercompressed texture must cleanly upload 1x1 fallback
        let bad_ktx2 = TextureData {
            name: "UnsupportedKtx2".to_string(),
            width: 64,
            height: 64,
            format: TextureFormat::Ktx2Compressed {
                vk_format: 145,
                supercompression: 1,
            },
            bytes: vec![0xAA; 16],
        };
        let _t2 = GpuTexture::from_texture_data(&ctx.device, &ctx.queue, &bad_ktx2);
        let validation_err = pollster::block_on(ctx.device.pop_error_scope());
        assert!(
            validation_err.is_none(),
            "GpuTexture fallback produced GPU validation error: {validation_err:?}"
        );
    }

    #[test]
    fn packs_octahedral_tangents_into_normal_finite_floats() {
        assert_eq!(pack_tangent_f32([0.0, 0.0, 0.0, 1.0]).to_bits(), 0);
        for t in [
            [1.0, 0.0, 0.0, 1.0],
            [0.0, 1.0, 0.0, -1.0],
            [0.0, 0.0, -1.0, 1.0],
            [-0.577, -0.577, -0.577, -1.0],
        ] {
            let f = pack_tangent_f32(t);
            assert!(
                f.is_normal() && f > 0.0,
                "packed tangent must be normal finite f32"
            );
            let bits = f.to_bits();
            let qx = (bits & 8191) as f32 * (2.0 / 8191.0) - 1.0;
            let qy = ((bits >> 13) & 8191) as f32 * (2.0 / 8191.0) - 1.0;
            let sign = if ((bits >> 26) & 1) != 0 { 1.0 } else { -1.0 };
            let z = 1.0 - qx.abs() - qy.abs();
            let (dx, dy) = if z < 0.0 {
                (
                    (1.0 - qy.abs()) * if qx >= 0.0 { 1.0 } else { -1.0 },
                    (1.0 - qx.abs()) * if qy >= 0.0 { 1.0 } else { -1.0 },
                )
            } else {
                (qx, qy)
            };
            let decoded = ogre_core::Vec3::new(dx, dy, z).normalize();
            let expected = ogre_core::Vec3::new(t[0], t[1], t[2]).normalize();
            assert!((decoded - expected).length() < 0.002);
            assert_eq!(sign, t[3]);
        }
    }
}
