use crate::backend::{BackendKind, RenderConfig};
use crate::compositor::CompositorConfig;
use crate::debug_draw::{DebugDrawFlags, DebugLineBatch, DebugVertex};
use crate::error::RenderError;
use crate::ibl::{parse_radiance_hdr, GpuIblResources};
use crate::renderer::{
    FrameRenderStats, InstanceData, InstancedBatch, DEBUG_WGSL_SOURCE, PBR_WGSL_SOURCE,
    POSTPROCESS_WGSL_SOURCE, SHADOW_WGSL_SOURCE,
};
use crate::uniforms::{
    compute_csm_light_vps, CameraUniform, CompositorUniform, LightArrayUniform, MaterialUniform,
    ShadowCascadeUniform, SkinUniform, SHADOW_ATLAS_HEIGHT, SHADOW_ATLAS_WIDTH,
    SHADOW_CASCADE_COUNT, SHADOW_TILE_SIZE,
};
use ogre_assets::{AlphaMode, MeshData, PbrMaterial, TextureData, TextureFormat, Vertex};
use ogre_core::{Camera, Mat4, SceneManager};
use std::collections::{HashMap, HashSet};
use std::mem::size_of;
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

/// Rounds `value` up to the nearest multiple of `alignment`.
pub const fn align_up(value: u64, alignment: u64) -> u64 {
    if alignment == 0 {
        return value;
    }
    value.div_ceil(alignment) * alignment
}

/// Uploaded GPU vertex and index buffers for a single [`MeshData`].
pub struct GpuMesh {
    pub vertex_buffer: wgpu::Buffer,
    pub index_buffer: wgpu::Buffer,
    pub index_count: u32,
}

impl GpuMesh {
    pub fn from_mesh_data(device: &wgpu::Device, mesh: &MeshData) -> Self {
        let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(&format!("OgreWM VertexBuffer {}", mesh.name)),
            contents: bytemuck::cast_slice(&mesh.vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });

        let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(&format!("OgreWM IndexBuffer {}", mesh.name)),
            contents: bytemuck::cast_slice(&mesh.indices),
            usage: wgpu::BufferUsages::INDEX,
        });

        Self {
            vertex_buffer,
            index_buffer,
            index_count: mesh.indices.len() as u32,
        }
    }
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
            &data.bytes[..expected],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * width),
                rows_per_image: Some(height),
            },
            size,
        );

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
    surface: wgpu::Surface<'static>,
    surface_config: wgpu::SurfaceConfiguration,
    device: wgpu::Device,
    queue: wgpu::Queue,
    backend: BackendKind,
    clear_color: wgpu::Color,
    compositor: CompositorConfig,

    // Offscreen targets & depth buffers
    scene_color_format: wgpu::TextureFormat,
    _scene_color_texture: wgpu::Texture,
    scene_color_view: wgpu::TextureView,
    _depth_texture: wgpu::Texture,
    depth_view: wgpu::TextureView,
    _shadow_texture: wgpu::Texture,
    shadow_view: wgpu::TextureView,

    // Pipelines
    shadow_pipeline: wgpu::RenderPipeline,
    pbr_pipeline: wgpu::RenderPipeline,
    pbr_double_sided_pipeline: wgpu::RenderPipeline,
    pbr_transparent_pipeline: wgpu::RenderPipeline,
    debug_pipeline: wgpu::RenderPipeline,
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
    material_staging: Vec<u8>,
    material_sampler: wgpu::Sampler,
    default_white_tex: GpuTexture,
    default_normal_tex: GpuTexture,
    default_orm_tex: GpuTexture,
    gpu_textures: HashMap<u32, GpuTexture>,
    material_bind_group_cache: HashMap<MaterialTextureKey, wgpu::BindGroup>,

    // Instanced vertex buffer
    instance_buffer: wgpu::Buffer,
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

        let optional_compression = (wgpu::Features::TEXTURE_COMPRESSION_BC
            | wgpu::Features::TEXTURE_COMPRESSION_ETC2
            | wgpu::Features::TEXTURE_COMPRESSION_ASTC)
            & adapter.features();

        let (device, queue) = adapter
            .request_device(
                &wgpu::DeviceDescriptor {
                    label: Some("OgreWM Device"),
                    required_features: optional_compression,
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

        let (scene_color_texture, scene_color_view) =
            create_scene_color_texture(&device, width, height, scene_color_format);
        let (depth_texture, depth_view) = create_depth_texture(&device, width, height);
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
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let shadow_cascade_stride = align_up(size_of::<ShadowCascadeUniform>() as u64, alignment);
        let shadow_cascade_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("OgreWM CSM Cascade Uniforms"),
            size: shadow_cascade_stride * (SHADOW_CASCADE_COUNT as u64),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let default_compositor = CompositorConfig::default();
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

        // Shared vertex (56 bytes with skinning attributes) + instance buffer layouts
        let vertex_layout = wgpu::VertexBufferLayout {
            array_stride: size_of::<Vertex>() as wgpu::BufferAddress,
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
                wgpu::VertexAttribute {
                    offset: 24,
                    shader_location: 2,
                    format: wgpu::VertexFormat::Float32x2,
                },
                wgpu::VertexAttribute {
                    offset: 32,
                    shader_location: 3,
                    format: wgpu::VertexFormat::Uint16x4,
                },
                wgpu::VertexAttribute {
                    offset: 40,
                    shader_location: 4,
                    format: wgpu::VertexFormat::Float32x4,
                },
            ],
        };

        let instance_layout = wgpu::VertexBufferLayout {
            array_stride: size_of::<InstanceData>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 5,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 16,
                    shader_location: 6,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 32,
                    shader_location: 7,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 48,
                    shader_location: 8,
                    format: wgpu::VertexFormat::Float32x4,
                },
            ],
        };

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
        let shadow_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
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
        });

        // 2. Main PBR Pipeline
        let pbr_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("OgreWM PBR Shader"),
            source: wgpu::ShaderSource::Wgsl(PBR_WGSL_SOURCE.into()),
        });
        let pbr_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("OgreWM PBR PipelineLayout"),
            bind_group_layouts: &[&frame_bind_group_layout, &material_bind_group_layout],
            push_constant_ranges: &[],
        });
        let pbr_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("OgreWM PBR Opaque Pipeline"),
            layout: Some(&pbr_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &pbr_shader,
                entry_point: Some("vs_main"),
                buffers: &[vertex_layout.clone(), instance_layout.clone()],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &pbr_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: scene_color_format,
                    blend: Some(wgpu::BlendState::REPLACE),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: true,
                depth_compare: wgpu::CompareFunction::Less,
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let pbr_double_sided_pipeline =
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("OgreWM PBR Double-Sided Pipeline"),
                layout: Some(&pbr_pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &pbr_shader,
                    entry_point: Some("vs_main"),
                    buffers: &[vertex_layout.clone(), instance_layout.clone()],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &pbr_shader,
                    entry_point: Some("fs_main"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: scene_color_format,
                        blend: Some(wgpu::BlendState::REPLACE),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    front_face: wgpu::FrontFace::Ccw,
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: true,
                    depth_compare: wgpu::CompareFunction::Less,
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                multiview: None,
                cache: None,
            });

        let pbr_transparent_pipeline =
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("OgreWM PBR Transparent Pipeline"),
                layout: Some(&pbr_pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &pbr_shader,
                    entry_point: Some("vs_main"),
                    buffers: &[vertex_layout, instance_layout],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &pbr_shader,
                    entry_point: Some("fs_main"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: scene_color_format,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    front_face: wgpu::FrontFace::Ccw,
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: false,
                    depth_compare: wgpu::CompareFunction::Less,
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                multiview: None,
                cache: None,
            });

        // 2c. World-Space Debug Draw LineList Pipeline (AABB wireframes & light gizmos)
        let debug_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("OgreWM Debug Line Shader"),
            source: wgpu::ShaderSource::Wgsl(DEBUG_WGSL_SOURCE.into()),
        });
        let debug_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("OgreWM Debug PipelineLayout"),
                bind_group_layouts: &[&frame_bind_group_layout],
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
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });
        let debug_vertex_capacity = 512usize;
        let debug_vertex_buffer = create_debug_vertex_buffer(&device, debug_vertex_capacity);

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
            surface,
            surface_config,
            device,
            queue,
            backend,
            clear_color,
            compositor: default_compositor,
            scene_color_format,
            _scene_color_texture: scene_color_texture,
            scene_color_view,
            _depth_texture: depth_texture,
            depth_view,
            _shadow_texture: shadow_texture,
            shadow_view,
            shadow_pipeline,
            pbr_pipeline,
            pbr_double_sided_pipeline,
            pbr_transparent_pipeline,
            debug_pipeline,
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
            material_staging: vec![0u8; INITIAL_BATCH_CAPACITY * material_stride as usize],
            material_sampler,
            default_white_tex,
            default_normal_tex,
            default_orm_tex,
            gpu_textures: HashMap::new(),
            material_bind_group_cache: HashMap::new(),
            instance_buffer,
            instance_capacity: INITIAL_INSTANCE_CAPACITY,
            post_bind_group_layout,
            post_uniform_buffer,
            post_sampler,
            post_bind_group,
            gpu_meshes: HashMap::new(),
        })
    }

    pub const fn backend(&self) -> BackendKind {
        self.backend
    }

    pub const fn compositor(&self) -> &CompositorConfig {
        &self.compositor
    }

    pub fn set_compositor(&mut self, config: CompositorConfig) {
        if config.environment != self.compositor.environment {
            self.ibl.upload_preset(&self.queue, config.environment);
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
        self.skin_staging[offset..offset + bytes.len()].copy_from_slice(bytes);
        self.queue
            .write_buffer(&self.skin_buffer, offset as u64, bytes);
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
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            });
        self.skin_capacity = next_cap;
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
        self.surface_config.width = w;
        self.surface_config.height = h;
        self.surface.configure(&self.device, &self.surface_config);

        let (scene_tex, scene_view) =
            create_scene_color_texture(&self.device, w, h, self.scene_color_format);
        self._scene_color_texture = scene_tex;
        self.scene_color_view = scene_view;

        let (depth_texture, depth_view) = create_depth_texture(&self.device, w, h);
        self._depth_texture = depth_texture;
        self.depth_view = depth_view;

        self.post_bind_group = create_post_bind_group(
            &self.device,
            &self.post_bind_group_layout,
            &self.post_uniform_buffer,
            &self.scene_color_view,
            &self.post_sampler,
        );
    }

    pub fn upload_mesh(&mut self, mesh_id: u32, mesh: &MeshData) {
        let gpu_mesh = GpuMesh::from_mesh_data(&self.device, mesh);
        self.gpu_meshes.insert(mesh_id, gpu_mesh);
    }

    /// Evaluates weighted morph targets on `base` and re-uploads the deformed mesh to `mesh_id`.
    pub fn update_morphed_mesh(&mut self, mesh_id: u32, base: &MeshData, weights: &[f32]) {
        let morphed = base.evaluate_morphed(weights);
        self.upload_mesh(mesh_id, &morphed);
    }

    pub fn upload_texture(&mut self, texture_id: u32, texture: &TextureData) {
        let gpu_tex = GpuTexture::from_texture_data(&self.device, &self.queue, texture);
        self.gpu_textures.insert(texture_id, gpu_tex);
        self.material_bind_group_cache.clear();
    }

    /// Releases a GPU mesh buffer from VRAM. Returns `true` if the mesh was resident.
    pub fn unload_mesh(&mut self, mesh_id: u32) -> bool {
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
        self.material_staging
            .resize(next_cap * self.material_stride as usize, 0);
        self.material_bind_group_cache.clear();
    }

    fn ensure_instance_capacity(&mut self, required: usize) {
        if required <= self.instance_capacity {
            return;
        }
        let next_cap = required.next_power_of_two().max(INITIAL_INSTANCE_CAPACITY);
        self.instance_buffer = create_instance_buffer(&self.device, next_cap);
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
        self.ensure_active_meshes_uploaded(batches, meshes);
        self.ensure_active_textures_uploaded(batches, materials, textures);
        self.ensure_material_capacity(batches.len().max(1));
        self.ensure_instance_capacity(instances.len().max(1));

        let fallback_cam = Camera::new_perspective(
            "FallbackCamera",
            self.surface_config.width as f32 / self.surface_config.height as f32,
        );
        let active_camera = scene.active_camera().unwrap_or(&fallback_cam);
        let primary_dir_light = scene
            .lights()
            .iter()
            .find(|l| matches!(l.light_type, ogre_core::LightType::Directional))
            .or_else(|| scene.lights().first());
        let (cascade_vps, cascade_splits) = compute_csm_light_vps(active_camera, primary_dir_light);
        let cam_uniform = CameraUniform::from_camera(active_camera, cascade_vps, cascade_splits);
        let light_uniform =
            LightArrayUniform::from_scene(scene.lights(), scene.ambient_light(), &self.compositor);
        let post_uniform = CompositorUniform::from_config(
            &self.compositor,
            self.surface_config.width,
            self.surface_config.height,
            self.surface_config.format.is_srgb(),
        );

        let mut cascade_staging =
            vec![0u8; (self.shadow_cascade_stride as usize) * SHADOW_CASCADE_COUNT];
        for (i, vp) in cascade_vps.iter().enumerate() {
            let cu = ShadowCascadeUniform::from_matrix(*vp);
            let b = bytemuck::bytes_of(&cu);
            let off = i * (self.shadow_cascade_stride as usize);
            cascade_staging[off..off + b.len()].copy_from_slice(b);
        }
        self.queue
            .write_buffer(&self.shadow_cascade_buffer, 0, &cascade_staging);
        self.queue
            .write_buffer(&self.camera_buffer, 0, bytemuck::bytes_of(&cam_uniform));
        self.queue
            .write_buffer(&self.light_buffer, 0, bytemuck::bytes_of(&light_uniform));
        self.queue.write_buffer(
            &self.post_uniform_buffer,
            0,
            bytemuck::bytes_of(&post_uniform),
        );

        if !instances.is_empty() {
            self.queue
                .write_buffer(&self.instance_buffer, 0, bytemuck::cast_slice(instances));
        }

        let default_mat = PbrMaterial::default();
        let mat_stride = self.material_stride as usize;
        let mut batch_keys: Vec<MaterialTextureKey> = Vec::with_capacity(batches.len());
        let mut opaque_slots: Vec<usize> = Vec::with_capacity(batches.len());
        let mut double_sided_slots: Vec<usize> = Vec::new();
        let mut transparent_slots: Vec<(usize, f32)> = Vec::new();
        let cam_pos = active_camera.position;

        for (slot, batch) in batches.iter().enumerate() {
            let mat_ref = materials
                .get(batch.material_id.0 as usize)
                .unwrap_or(&default_mat);
            let mat_u = MaterialUniform::from_pbr(mat_ref);
            let bytes = bytemuck::bytes_of(&mat_u);
            let start = slot * mat_stride;
            self.material_staging[start..start + bytes.len()].copy_from_slice(bytes);
            let orm_tex = mat_ref
                .metallic_roughness_texture
                .or(mat_ref.occlusion_texture);
            self.get_or_create_material_bind_group(
                mat_ref.base_color_texture,
                mat_ref.normal_texture,
                orm_tex,
                mat_ref.emissive_texture,
            );
            batch_keys.push((
                mat_ref.base_color_texture,
                mat_ref.normal_texture,
                orm_tex,
                mat_ref.emissive_texture,
            ));

            if matches!(mat_ref.alpha_mode, AlphaMode::Blend) {
                let first_pos = instances
                    .get(batch.first_instance as usize)
                    .map(|inst| {
                        ogre_core::Vec3::new(
                            inst.model_col3[0],
                            inst.model_col3[1],
                            inst.model_col3[2],
                        )
                    })
                    .unwrap_or(ogre_core::Vec3::ZERO);
                transparent_slots.push((slot, cam_pos.distance_squared(first_pos)));
            } else if mat_ref.double_sided {
                double_sided_slots.push(slot);
            } else {
                opaque_slots.push(slot);
            }
        }
        // Sort transparent batches back-to-front relative to camera position.
        transparent_slots.sort_unstable_by(|a, b| b.1.total_cmp(&a.1));

        if !batches.is_empty() {
            self.queue.write_buffer(
                &self.material_buffer,
                0,
                &self.material_staging[..batches.len() * mat_stride],
            );
        }

        let output = match self.surface.get_current_texture() {
            Ok(frame) => frame,
            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                self.surface.configure(&self.device, &self.surface_config);
                return Ok(FrameRenderStats::default());
            }
            Err(err) => return Err(RenderError::SurfaceError(err.to_string())),
        };

        let swapchain_view = output
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("OgreWM Compositor Frame Encoder"),
            });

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

        // Pass 1: 3-Cascade Directional Shadow Map Atlas (1536x512, single render pass via viewports)
        if self.compositor.shadows_enabled && !batches.is_empty() {
            let mut shadow_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("OgreWM CSM Shadow RenderPass"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.shadow_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });

            shadow_pass.set_pipeline(&self.shadow_pipeline);
            shadow_pass.set_vertex_buffer(1, self.instance_buffer.slice(..));

            for cascade_idx in 0..SHADOW_CASCADE_COUNT {
                let tile_x = (cascade_idx as u32) * SHADOW_TILE_SIZE;
                shadow_pass.set_viewport(
                    tile_x as f32,
                    0.0,
                    SHADOW_TILE_SIZE as f32,
                    SHADOW_TILE_SIZE as f32,
                    0.0,
                    1.0,
                );
                shadow_pass.set_scissor_rect(tile_x, 0, SHADOW_TILE_SIZE, SHADOW_TILE_SIZE);
                let dyn_off = (cascade_idx as u32) * (self.shadow_cascade_stride as u32);

                for batch in batches {
                    if !batch.cast_shadows || batch.instance_count == 0 {
                        continue;
                    }
                    let Some(gpu_mesh) = self.gpu_meshes.get(&batch.mesh_id.0) else {
                        continue;
                    };
                    if gpu_mesh.index_count == 0 {
                        continue;
                    }
                    let skin_slot = (batch.skin_index as usize).min(self.skin_capacity - 1) as u32;
                    let skin_off = skin_slot * (self.skin_stride as u32);
                    shadow_pass.set_bind_group(0, &self.shadow_bind_group, &[dyn_off, skin_off]);
                    shadow_pass.set_vertex_buffer(0, gpu_mesh.vertex_buffer.slice(..));
                    shadow_pass.set_index_buffer(
                        gpu_mesh.index_buffer.slice(..),
                        wgpu::IndexFormat::Uint32,
                    );
                    let end = batch.first_instance + batch.instance_count;
                    shadow_pass.draw_indexed(0..gpu_mesh.index_count, 0, batch.first_instance..end);
                }
            }
        }

        // Pass 2: Main Offscreen Instanced PBR Pass
        let mut draw_calls = 0u32;
        {
            let mut scene_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("OgreWM Scene PBR RenderPass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.scene_color_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(self.clear_color),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });

            // 2a. Opaque PBR batches (depth write ON)
            scene_pass.set_pipeline(&self.pbr_pipeline);
            if !instances.is_empty() {
                scene_pass.set_vertex_buffer(1, self.instance_buffer.slice(..));
            }

            for &slot in &opaque_slots {
                let batch = &batches[slot];
                if batch.instance_count == 0 {
                    continue;
                }
                let Some(gpu_mesh) = self.gpu_meshes.get(&batch.mesh_id.0) else {
                    continue;
                };
                if gpu_mesh.index_count == 0 {
                    continue;
                }
                let Some(mat_bg) = self.material_bind_group_cache.get(&batch_keys[slot]) else {
                    continue;
                };
                let skin_slot = (batch.skin_index as usize).min(self.skin_capacity - 1) as u32;
                let skin_off = skin_slot * (self.skin_stride as u32);
                let mat_offset = (slot as u32) * (self.material_stride as u32);
                scene_pass.set_bind_group(0, &self.frame_bind_group, &[skin_off]);
                scene_pass.set_bind_group(1, mat_bg, &[mat_offset]);
                scene_pass.set_vertex_buffer(0, gpu_mesh.vertex_buffer.slice(..));
                scene_pass
                    .set_index_buffer(gpu_mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                let end = batch.first_instance + batch.instance_count;
                scene_pass.draw_indexed(0..gpu_mesh.index_count, 0, batch.first_instance..end);
                draw_calls += 1;
            }

            // 2a-ii. Double-sided opaque PBR batches (cull_mode: None)
            if !double_sided_slots.is_empty() {
                scene_pass.set_pipeline(&self.pbr_double_sided_pipeline);
                for &slot in &double_sided_slots {
                    let batch = &batches[slot];
                    if batch.instance_count == 0 {
                        continue;
                    }
                    let Some(gpu_mesh) = self.gpu_meshes.get(&batch.mesh_id.0) else {
                        continue;
                    };
                    if gpu_mesh.index_count == 0 {
                        continue;
                    }
                    let Some(mat_bg) = self.material_bind_group_cache.get(&batch_keys[slot]) else {
                        continue;
                    };
                    let skin_slot = (batch.skin_index as usize).min(self.skin_capacity - 1) as u32;
                    let skin_off = skin_slot * (self.skin_stride as u32);
                    let mat_offset = (slot as u32) * (self.material_stride as u32);
                    scene_pass.set_bind_group(0, &self.frame_bind_group, &[skin_off]);
                    scene_pass.set_bind_group(1, mat_bg, &[mat_offset]);
                    scene_pass.set_vertex_buffer(0, gpu_mesh.vertex_buffer.slice(..));
                    scene_pass.set_index_buffer(
                        gpu_mesh.index_buffer.slice(..),
                        wgpu::IndexFormat::Uint32,
                    );
                    let end = batch.first_instance + batch.instance_count;
                    scene_pass.draw_indexed(0..gpu_mesh.index_count, 0, batch.first_instance..end);
                    draw_calls += 1;
                }
            }

            // 2b. Back-to-front Transparent PBR batches (depth write OFF, alpha blending ON)
            if !transparent_slots.is_empty() {
                scene_pass.set_pipeline(&self.pbr_transparent_pipeline);
                for &(slot, _) in &transparent_slots {
                    let batch = &batches[slot];
                    if batch.instance_count == 0 {
                        continue;
                    }
                    let Some(gpu_mesh) = self.gpu_meshes.get(&batch.mesh_id.0) else {
                        continue;
                    };
                    if gpu_mesh.index_count == 0 {
                        continue;
                    }
                    let Some(mat_bg) = self.material_bind_group_cache.get(&batch_keys[slot]) else {
                        continue;
                    };
                    let skin_slot = (batch.skin_index as usize).min(self.skin_capacity - 1) as u32;
                    let skin_off = skin_slot * (self.skin_stride as u32);
                    let mat_offset = (slot as u32) * (self.material_stride as u32);
                    scene_pass.set_bind_group(0, &self.frame_bind_group, &[skin_off]);
                    scene_pass.set_bind_group(1, mat_bg, &[mat_offset]);
                    scene_pass.set_vertex_buffer(0, gpu_mesh.vertex_buffer.slice(..));
                    scene_pass.set_index_buffer(
                        gpu_mesh.index_buffer.slice(..),
                        wgpu::IndexFormat::Uint32,
                    );
                    let end = batch.first_instance + batch.instance_count;
                    scene_pass.draw_indexed(0..gpu_mesh.index_count, 0, batch.first_instance..end);
                    draw_calls += 1;
                }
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

        // Pass 3: Compositor Post-Process (Bloom + FXAA + ACES Tone Mapping) -> Swapchain
        {
            let mut post_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("OgreWM Compositor PostProcess Pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &swapchain_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            post_pass.set_pipeline(&self.post_pipeline);
            post_pass.set_bind_group(0, &self.post_bind_group, &[]);
            post_pass.draw(0..3, 0..1);
        }

        self.queue.submit(std::iter::once(encoder.finish()));
        output.present();

        Ok(FrameRenderStats {
            draw_calls,
            instance_count: instances.len() as u32,
            culled_entities: scene.last_culling_stats().culled_entities as u32,
            debug_line_count: debug_vertex_count / 2,
        })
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

fn create_depth_texture(
    device: &wgpu::Device,
    width: u32,
    height: u32,
) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("OgreWM Depth Texture"),
        size: wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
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
        size: (size_of::<InstanceData>() * capacity) as u64,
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
        ],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::renderer::WgpuContext;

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

        let _ = (shadow_mod, pbr_mod, post_mod, debug_mod);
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
}
