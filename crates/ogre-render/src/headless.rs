use crate::backend::RenderConfig;
use crate::compositor::CompositorConfig;
use crate::error::RenderError;
use crate::ibl::GpuIblResources;
use crate::pipeline::{
    align_up, create_skybox_pipeline, stream_layouts, supports_msaa4, GpuMesh, GpuTexture,
    KawaseBloom, StreamInstance,
};
use crate::renderer::{
    RenderQueue, WgpuContext, PBR_WGSL_SOURCE, POSTPROCESS_WGSL_SOURCE, SHADOW_WGSL_SOURCE,
};
use crate::uniforms::{
    compute_csm_light_vps, compute_spot_light_vp, primary_spot_light_slot, CameraUniform,
    CompositorUniform, LightArrayUniform, MaterialUniform, ShadowCascadeUniform, SkinUniform,
    SHADOW_ATLAS_HEIGHT, SHADOW_ATLAS_TILES, SHADOW_ATLAS_WIDTH, SHADOW_CASCADE_COUNT,
    SHADOW_TILE_SIZE,
};
use ogre_assets::{MeshData, PbrMaterial, TextureData};
use ogre_core::{Camera, LightType, Mat4, SceneManager};
use std::collections::HashMap;
use std::mem::size_of;
use std::num::NonZeroU64;

/// Offscreen rendered RGBA8 framebuffer returned by [`render_offscreen_rgba`].
#[derive(Debug, Clone)]
pub struct OffscreenFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl OffscreenFrame {
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let idx = ((y * self.width + x) * 4) as usize;
        [
            self.rgba[idx],
            self.rgba[idx + 1],
            self.rgba[idx + 2],
            self.rgba[idx + 3],
        ]
    }

    pub fn mean_luma(&self) -> f32 {
        if self.rgba.is_empty() {
            return 0.0;
        }
        let mut sum = 0.0f64;
        for chunk in self.rgba.chunks_exact(4) {
            sum += 0.299 * f64::from(chunk[0])
                + 0.587 * f64::from(chunk[1])
                + 0.114 * f64::from(chunk[2]);
        }
        (sum / (self.width as f64 * self.height as f64)) as f32
    }

    /// Computes Structural Similarity Index (SSIM, Wang et al. 2004) over 8x8 blocks across
    /// RGB channels (`1.0` = identical, `< 1.0` = structural/luminance divergence).
    pub fn ssim_rgb(&self, other: &Self) -> f64 {
        if self.width != other.width
            || self.height != other.height
            || self.rgba.len() != other.rgba.len()
            || self.rgba.is_empty()
        {
            return 0.0;
        }
        const C1: f64 = (0.01 * 255.0) * (0.01 * 255.0);
        const C2: f64 = (0.03 * 255.0) * (0.03 * 255.0);
        let block = 8u32.min(self.width).min(self.height).max(1);
        let mut ssim_sum = 0.0f64;
        let mut block_count = 0u64;

        let mut by = 0u32;
        while by < self.height {
            let y_end = (by + block).min(self.height);
            let mut bx = 0u32;
            while bx < self.width {
                let x_end = (bx + block).min(self.width);
                let n = f64::from((x_end - bx) * (y_end - by));
                for ch in 0..3usize {
                    let mut mean_a = 0.0f64;
                    let mut mean_b = 0.0f64;
                    for y in by..y_end {
                        for x in bx..x_end {
                            let idx = ((y * self.width + x) * 4) as usize + ch;
                            mean_a += f64::from(self.rgba[idx]);
                            mean_b += f64::from(other.rgba[idx]);
                        }
                    }
                    mean_a /= n;
                    mean_b /= n;
                    let mut var_a = 0.0f64;
                    let mut var_b = 0.0f64;
                    let mut cov = 0.0f64;
                    for y in by..y_end {
                        for x in bx..x_end {
                            let idx = ((y * self.width + x) * 4) as usize + ch;
                            let da = f64::from(self.rgba[idx]) - mean_a;
                            let db = f64::from(other.rgba[idx]) - mean_b;
                            var_a += da * da;
                            var_b += db * db;
                            cov += da * db;
                        }
                    }
                    let denom = (n - 1.0).max(1.0);
                    var_a /= denom;
                    var_b /= denom;
                    cov /= denom;
                    let num = (2.0 * mean_a * mean_b + C1) * (2.0 * cov + C2);
                    let den = (mean_a * mean_a + mean_b * mean_b + C1) * (var_a + var_b + C2);
                    ssim_sum += num / den;
                    block_count += 1;
                }
                bx += block;
            }
            by += block;
        }
        if block_count == 0 {
            0.0
        } else {
            ssim_sum / (block_count as f64)
        }
    }
}

/// Renders a complete Shadow -> Instanced PBR -> Compositor Post-Process frame into an
/// offscreen RGBA8 GPU texture and reads back the exact pixel bytes for visual regression testing.
pub async fn render_offscreen_rgba(
    config: &RenderConfig,
    scene: &mut SceneManager,
    meshes: &[MeshData],
    materials: &[PbrMaterial],
    textures: &[TextureData],
    compositor: CompositorConfig,
) -> Result<OffscreenFrame, RenderError> {
    render_offscreen_rgba_multi_skin(config, scene, meshes, materials, textures, compositor, &[])
        .await
}

/// Offscreen GPU render helper accepting a single skeleton palette (bound to slot `1`).
pub async fn render_offscreen_rgba_skinned(
    config: &RenderConfig,
    scene: &mut SceneManager,
    meshes: &[MeshData],
    materials: &[PbrMaterial],
    textures: &[TextureData],
    compositor: CompositorConfig,
    skin_matrices: &[Mat4],
) -> Result<OffscreenFrame, RenderError> {
    let palettes = if skin_matrices.is_empty() {
        Vec::new()
    } else {
        vec![skin_matrices.to_vec()]
    };
    render_offscreen_rgba_multi_skin(
        config, scene, meshes, materials, textures, compositor, &palettes,
    )
    .await
}

/// Offscreen GPU render helper supporting multiple independent dynamic-offset skeleton palettes
/// (slot `0` = identity, slots `1..=palettes.len()` = per-character skinning palettes).
pub async fn render_offscreen_rgba_multi_skin(
    config: &RenderConfig,
    scene: &mut SceneManager,
    meshes: &[MeshData],
    materials: &[PbrMaterial],
    textures: &[TextureData],
    compositor: CompositorConfig,
    skin_palettes: &[Vec<Mat4>],
) -> Result<OffscreenFrame, RenderError> {
    let w = config.width.max(1);
    let h = config.height.max(1);
    let clear_color = config.clear_color;

    let cfg = RenderConfig {
        width: w,
        height: h,
        clear_color,
        preference: config.preference,
    };
    let ctx = WgpuContext::initialize(&cfg, None).await?;
    #[cfg(test)]
    {
        let info = ctx.adapter.get_info();
        eprintln!(
            "[ogre-render GPU] adapter='{}' backend={:?} device_type={:?} driver='{}'",
            info.name, info.backend, info.device_type, info.driver
        );
    }
    let device = &ctx.device;
    let queue = &ctx.queue;

    scene.update_scene_graph();
    scene.update_active_camera_aspect(w as f32 / h as f32);
    let mut rq = RenderQueue::new();
    rq.extract_visible_from_scene(scene);

    let scene_format = wgpu::TextureFormat::Rgba16Float;
    let out_format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let depth_format = wgpu::TextureFormat::Depth24Plus;
    let shadow_format = wgpu::TextureFormat::Depth32Float;
    let active_msaa = if compositor.msaa_samples >= 4
        && supports_msaa4(&ctx.adapter, ctx.backend, scene_format)
    {
        4
    } else {
        1
    };

    let make_tex = |label, tw, th, fmt, samples, usage| {
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: tw,
                height: th,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: samples,
            dimension: wgpu::TextureDimension::D2,
            format: fmt,
            usage,
            view_formats: &[],
        })
    };

    let scene_tex = make_tex(
        "OffscreenScene",
        w,
        h,
        scene_format,
        1,
        wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
    );
    let scene_view = scene_tex.create_view(&wgpu::TextureViewDescriptor::default());

    let msaa_tex = (active_msaa > 1).then(|| {
        make_tex(
            "OffscreenSceneMsaa",
            w,
            h,
            scene_format,
            active_msaa,
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        )
    });
    let msaa_view = msaa_tex
        .as_ref()
        .map(|t| t.create_view(&wgpu::TextureViewDescriptor::default()));

    let out_tex = make_tex(
        "OffscreenOut",
        w,
        h,
        out_format,
        1,
        wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
    );
    let out_view = out_tex.create_view(&wgpu::TextureViewDescriptor::default());

    let depth_tex = make_tex(
        "OffscreenDepth",
        w,
        h,
        depth_format,
        active_msaa,
        wgpu::TextureUsages::RENDER_ATTACHMENT,
    );
    let depth_view = depth_tex.create_view(&wgpu::TextureViewDescriptor::default());

    let shadow_tex = make_tex(
        "OffscreenShadowCsm",
        SHADOW_ATLAS_WIDTH,
        SHADOW_ATLAS_HEIGHT,
        shadow_format,
        1,
        wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
    );
    let shadow_view = shadow_tex.create_view(&wgpu::TextureViewDescriptor::default());

    let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        compare: Some(wgpu::CompareFunction::LessEqual),
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });
    let linear_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });

    let white_tex = GpuTexture::from_texture_data(
        device,
        queue,
        &TextureData::solid_rgba("White", [255, 255, 255, 255], true),
    );
    let normal_tex = GpuTexture::from_texture_data(
        device,
        queue,
        &TextureData::solid_rgba("FlatNormal", [128, 128, 255, 255], false),
    );
    let orm_tex = GpuTexture::from_texture_data(
        device,
        queue,
        &TextureData::solid_rgba("DefaultOrm", [255, 255, 255, 255], false),
    );

    let mut gpu_textures: HashMap<u32, GpuTexture> = HashMap::new();
    for (idx, t) in textures.iter().enumerate() {
        gpu_textures.insert(idx as u32, GpuTexture::from_texture_data(device, queue, t));
    }

    let mut gpu_meshes: HashMap<u32, GpuMesh> = HashMap::new();
    for (idx, m) in meshes.iter().enumerate() {
        gpu_meshes.insert(idx as u32, GpuMesh::from_mesh_data(device, m));
    }

    let fallback_cam = Camera::new_perspective("OffscreenFallback", w as f32 / h as f32);
    let active_cam = scene.active_camera().unwrap_or(&fallback_cam);
    let primary_dir_light = scene
        .lights()
        .iter()
        .find(|l| matches!(l.light_type, LightType::Directional))
        .or_else(|| scene.lights().first());
    let (cascade_vps, cascade_splits) = compute_csm_light_vps(active_cam, primary_dir_light);
    let spot_shadow = primary_spot_light_slot(scene.lights())
        .map(|(slot, light)| (slot, compute_spot_light_vp(light)));
    let cam_u = CameraUniform::from_camera_full(
        active_cam,
        cascade_vps,
        cascade_splits,
        spot_shadow,
        &compositor,
    );
    let light_u = LightArrayUniform::from_scene_manager(scene, &compositor);
    let post_u = CompositorUniform::from_config(&compositor, w, h, out_format.is_srgb());

    let align = u64::from(device.limits().min_uniform_buffer_offset_alignment.max(256));
    let cascade_stride = align_up(size_of::<ShadowCascadeUniform>() as u64, align);
    let cascade_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("CsmSpotBuf"),
        size: cascade_stride * (SHADOW_ATLAS_TILES as u64),
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut cascade_staging = vec![0u8; (cascade_stride as usize) * SHADOW_ATLAS_TILES];
    for (i, vp) in cascade_vps.iter().enumerate() {
        let cu = ShadowCascadeUniform::from_matrix(*vp);
        let b = bytemuck::bytes_of(&cu);
        let off = i * (cascade_stride as usize);
        cascade_staging[off..off + b.len()].copy_from_slice(b);
    }
    if let Some((_, spot_vp)) = spot_shadow {
        let cu = ShadowCascadeUniform::from_matrix(spot_vp);
        let b = bytemuck::bytes_of(&cu);
        let off = SHADOW_CASCADE_COUNT * (cascade_stride as usize);
        cascade_staging[off..off + b.len()].copy_from_slice(b);
    }
    queue.write_buffer(&cascade_buf, 0, &cascade_staging);

    let cam_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("CamBuf"),
        size: size_of::<CameraUniform>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let light_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("LightBuf"),
        size: size_of::<LightArrayUniform>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let post_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("PostBuf"),
        size: size_of::<CompositorUniform>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let skin_stride = align_up(size_of::<SkinUniform>() as u64, align);
    let skin_slots = (skin_palettes.len() + 1).max(2);
    let mut skin_staging = vec![0u8; (skin_stride as usize) * skin_slots];
    let id_skin = SkinUniform::identity();
    let id_bytes = bytemuck::bytes_of(&id_skin);
    skin_staging[0..id_bytes.len()].copy_from_slice(id_bytes);
    for (idx, mats) in skin_palettes.iter().enumerate() {
        let su = SkinUniform::from_matrices(mats);
        let b = bytemuck::bytes_of(&su);
        let off = (idx + 1) * (skin_stride as usize);
        skin_staging[off..off + b.len()].copy_from_slice(b);
    }
    let skin_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("SkinBuf"),
        size: skin_staging.len() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&cam_buf, 0, bytemuck::bytes_of(&cam_u));
    queue.write_buffer(&light_buf, 0, bytemuck::bytes_of(&light_u));
    queue.write_buffer(&post_buf, 0, bytemuck::bytes_of(&post_u));
    queue.write_buffer(&skin_buf, 0, &skin_staging);

    let ibl = GpuIblResources::new(device, queue, compositor.environment);

    let batches = rq.batches();
    let instances = rq.instances();

    let mat_stride = align_up(size_of::<MaterialUniform>() as u64, align);
    let mat_cap = batches.len().max(1);
    let mat_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("MatBuf"),
        size: mat_stride * (mat_cap as u64),
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut mat_staging = vec![0u8; mat_cap * mat_stride as usize];
    let default_mat = PbrMaterial::default();
    for (slot, batch) in batches.iter().enumerate() {
        let mat_ref = materials
            .get(batch.material_id.0 as usize)
            .unwrap_or(&default_mat);
        let mu = MaterialUniform::from_pbr(mat_ref);
        let b = bytemuck::bytes_of(&mu);
        let off = slot * mat_stride as usize;
        mat_staging[off..off + b.len()].copy_from_slice(b);
    }
    queue.write_buffer(&mat_buf, 0, &mat_staging);

    let inst_cap = instances.len().max(1);
    let inst_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("InstBuf"),
        size: (size_of::<StreamInstance>() * inst_cap) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    if !instances.is_empty() {
        let data: Vec<_> = instances
            .iter()
            .map(|&transform| StreamInstance {
                transform,
                blend: [0.; 12],
            })
            .collect();
        queue.write_buffer(&inst_buf, 0, bytemuck::cast_slice(&data));
    }

    let shadow_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: None,
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: NonZeroU64::new(size_of::<ShadowCascadeUniform>() as u64),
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
    let shadow_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &shadow_bgl,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &cascade_buf,
                    offset: 0,
                    size: NonZeroU64::new(size_of::<ShadowCascadeUniform>() as u64),
                }),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &skin_buf,
                    offset: 0,
                    size: NonZeroU64::new(size_of::<SkinUniform>() as u64),
                }),
            },
        ],
    });

    let frame_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: None,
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
    let frame_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &frame_bgl,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: cam_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: light_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(&shadow_view),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::Sampler(&shadow_sampler),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &skin_buf,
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
    });

    let mat_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: None,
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

    let bloom = KawaseBloom::new(
        device,
        queue,
        w,
        h,
        scene_format,
        &scene_view,
        &linear_sampler,
    );

    let post_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: None,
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
    let post_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &post_bgl,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: post_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&scene_view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(&linear_sampler),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(bloom.view()),
            },
        ],
    });

    let (vertex_layout, inst_layout) = stream_layouts();

    let shadow_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(SHADOW_WGSL_SOURCE.into()),
    });
    let shadow_pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: Some(
            &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: &[&shadow_bgl],
                push_constant_ranges: &[],
            }),
        ),
        vertex: wgpu::VertexState {
            module: &shadow_shader,
            entry_point: Some("vs_shadow"),
            buffers: &[vertex_layout.clone(), inst_layout.clone()],
            compilation_options: Default::default(),
        },
        fragment: None,
        primitive: wgpu::PrimitiveState {
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: Some(wgpu::Face::Front),
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: shadow_format,
            depth_write_enabled: true,
            depth_compare: wgpu::CompareFunction::Less,
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        multiview: None,
        cache: None,
    });

    let pbr_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(PBR_WGSL_SOURCE.into()),
    });
    let pbr_pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: Some(
            &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: &[&frame_bgl, &mat_bgl],
                push_constant_ranges: &[],
            }),
        ),
        vertex: wgpu::VertexState {
            module: &pbr_shader,
            entry_point: Some("vs_main"),
            buffers: &[vertex_layout, inst_layout],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &pbr_shader,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format: scene_format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: Some(wgpu::Face::Back),
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: depth_format,
            depth_write_enabled: true,
            depth_compare: wgpu::CompareFunction::Less,
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: active_msaa,
            ..Default::default()
        },
        multiview: None,
        cache: None,
    });
    let skybox_pipe = create_skybox_pipeline(device, &frame_bgl, scene_format, active_msaa);

    let post_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(POSTPROCESS_WGSL_SOURCE.into()),
    });
    let post_pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: Some(
            &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: &[&post_bgl],
                push_constant_ranges: &[],
            }),
        ),
        vertex: wgpu::VertexState {
            module: &post_shader,
            entry_point: Some("vs_fullscreen"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &post_shader,
            entry_point: Some("fs_post"),
            targets: &[Some(wgpu::ColorTargetState {
                format: out_format,
                blend: Some(wgpu::BlendState::REPLACE),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview: None,
        cache: None,
    });

    let mut batch_bgs: Vec<wgpu::BindGroup> = Vec::with_capacity(batches.len());
    for batch in batches {
        let mat_ref = materials
            .get(batch.material_id.0 as usize)
            .unwrap_or(&default_mat);
        let albedo_view = mat_ref
            .base_color_texture
            .and_then(|id| gpu_textures.get(&id))
            .map(|t| &t.view)
            .unwrap_or(&white_tex.view);
        let normal_view = mat_ref
            .normal_texture
            .and_then(|id| gpu_textures.get(&id))
            .map(|t| &t.view)
            .unwrap_or(&normal_tex.view);
        let orm_view = mat_ref
            .metallic_roughness_texture
            .or(mat_ref.occlusion_texture)
            .and_then(|id| gpu_textures.get(&id))
            .map(|t| &t.view)
            .unwrap_or(&orm_tex.view);
        let emissive_view = mat_ref
            .emissive_texture
            .and_then(|id| gpu_textures.get(&id))
            .map(|t| &t.view)
            .unwrap_or(&white_tex.view);

        batch_bgs.push(device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &mat_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &mat_buf,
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
                    resource: wgpu::BindingResource::Sampler(&linear_sampler),
                },
            ],
        }));
    }

    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());

    let active_shadow_tiles = if spot_shadow.is_some() {
        SHADOW_ATLAS_TILES
    } else {
        SHADOW_CASCADE_COUNT
    };
    if light_u.shadow_params[0] > 0.0 && !batches.is_empty() {
        let mut sp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &shadow_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        sp.set_pipeline(&shadow_pipe);
        sp.set_vertex_buffer(1, inst_buf.slice(..));
        for tile_idx in 0..active_shadow_tiles {
            let tile_x = (tile_idx as u32) * SHADOW_TILE_SIZE;
            sp.set_viewport(
                tile_x as f32,
                0.0,
                SHADOW_TILE_SIZE as f32,
                SHADOW_TILE_SIZE as f32,
                0.0,
                1.0,
            );
            sp.set_scissor_rect(tile_x, 0, SHADOW_TILE_SIZE, SHADOW_TILE_SIZE);
            let dyn_off = (tile_idx as u32) * (cascade_stride as u32);
            for batch in batches {
                if !batch.cast_shadows {
                    continue;
                }
                if let Some(gm) = gpu_meshes.get(&batch.mesh_id.0) {
                    let s_slot = (batch.skin_index as usize).min(skin_slots - 1) as u32;
                    let s_off = s_slot * (skin_stride as u32);
                    sp.set_bind_group(0, &shadow_bg, &[dyn_off, s_off]);
                    sp.set_vertex_buffer(0, gm.vertex_buffer.slice(..));
                    sp.set_index_buffer(gm.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                    sp.draw_indexed(
                        0..gm.index_count,
                        0,
                        batch.first_instance..(batch.first_instance + batch.instance_count),
                    );
                }
            }
        }
    }

    {
        let (color_view, resolve_target, store_op) = match &msaa_view {
            Some(mv) => (mv, Some(&scene_view), wgpu::StoreOp::Discard),
            None => (&scene_view, None, wgpu::StoreOp::Store),
        };
        let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color_view,
                resolve_target,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: clear_color[0],
                        g: clear_color[1],
                        b: clear_color[2],
                        a: clear_color[3],
                    }),
                    store: store_op,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        rp.set_pipeline(&pbr_pipe);
        if !instances.is_empty() {
            rp.set_vertex_buffer(1, inst_buf.slice(..));
        }
        for (slot, batch) in batches.iter().enumerate() {
            if let Some(gm) = gpu_meshes.get(&batch.mesh_id.0) {
                let s_slot = (batch.skin_index as usize).min(skin_slots - 1) as u32;
                let s_off = s_slot * (skin_stride as u32);
                let offset = (slot as u32) * (mat_stride as u32);
                rp.set_bind_group(0, &frame_bg, &[s_off]);
                rp.set_bind_group(1, &batch_bgs[slot], &[offset]);
                rp.set_vertex_buffer(0, gm.vertex_buffer.slice(..));
                rp.set_index_buffer(gm.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                rp.draw_indexed(
                    0..gm.index_count,
                    0,
                    batch.first_instance..(batch.first_instance + batch.instance_count),
                );
            }
        }
        if compositor.skybox_enabled {
            rp.set_pipeline(&skybox_pipe);
            rp.set_bind_group(0, &frame_bg, &[0]);
            rp.draw(0..3, 0..1);
        }
    }

    if compositor.bloom_intensity > 0.001 {
        bloom.encode(&mut encoder);
    }

    {
        let mut pp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &out_view,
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
        pp.set_pipeline(&post_pipe);
        pp.set_bind_group(0, &post_bg, &[]);
        pp.draw(0..3, 0..1);
    }

    let unpadded_bpr = w * 4;
    let padded_bpr = align_up(u64::from(unpadded_bpr), 256) as u32;
    let readback_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("OffscreenReadback"),
        size: u64::from(padded_bpr) * u64::from(h),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });

    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &out_tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &readback_buf,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded_bpr),
                rows_per_image: Some(h),
            },
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );

    queue.submit(std::iter::once(encoder.finish()));

    let slice = readback_buf.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |res| {
        let _ = tx.send(res);
    });
    device.poll(wgpu::Maintain::Wait);

    rx.recv()
        .map_err(|err| RenderError::SurfaceError(err.to_string()))?
        .map_err(|err| RenderError::SurfaceError(err.to_string()))?;

    let mapped = slice.get_mapped_range();
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for row in 0..h as usize {
        let start = row * padded_bpr as usize;
        rgba.extend_from_slice(&mapped[start..start + unpadded_bpr as usize]);
    }
    drop(mapped);
    readback_buf.unmap();

    Ok(OffscreenFrame {
        width: w,
        height: h,
        rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ogre_core::{Light, MaterialId, MeshId, Vec3};

    #[test]
    fn gpu_pixel_regression_verifies_material_color_and_exposure() {
        let mut sm = SceneManager::new("PixelRegression");
        sm.create_camera("Cam", 1.0);
        if let Some(cam) = sm.active_camera_mut() {
            cam.position = Vec3::new(0.0, 0.0, 3.0);
            cam.target = Vec3::ZERO;
        }
        sm.create_light(Light::directional(
            "KeyLight",
            Vec3::new(-0.3, -0.4, -1.0),
            Vec3::ONE,
            2.5,
        ));

        let root = sm.root_scene_node();
        let cube_node = sm.create_scene_node(root, "CenterCube").unwrap();
        let entity = sm.create_entity("Cube", MeshId(0), MaterialId(0));
        sm.attach_entity_to_node(entity, cube_node).unwrap();

        let meshes = vec![MeshData::unit_cube("UnitCube")];
        let blue_mat = vec![PbrMaterial {
            base_color: [0.1, 0.25, 0.95, 1.0],
            metallic: 0.1,
            roughness: 0.35,
            ..PbrMaterial::default()
        }];
        let green_mat = vec![PbrMaterial {
            base_color: [0.1, 0.92, 0.2, 1.0],
            metallic: 0.1,
            roughness: 0.35,
            ..PbrMaterial::default()
        }];

        let offscreen_cfg = RenderConfig {
            width: 64,
            height: 64,
            clear_color: [0.02, 0.02, 0.04, 1.0],
            ..RenderConfig::default()
        };

        let blue_frame = match pollster::block_on(render_offscreen_rgba(
            &offscreen_cfg,
            &mut sm,
            &meshes,
            &blue_mat,
            &[],
            CompositorConfig::default(),
        )) {
            Ok(f) => f,
            Err(err) => {
                if std::env::var_os("OGRE_REQUIRE_GPU_TESTS").is_some() {
                    panic!("OGRE_REQUIRE_GPU_TESTS=1 set, but GPU render failed: {err}");
                }
                return;
            }
        };

        let center_blue = blue_frame.pixel(32, 32);
        let corner_bg = blue_frame.pixel(2, 2);
        assert!(
            center_blue[2] > center_blue[1] && center_blue[2] > corner_bg[2] + 30,
            "expected lit blue cube at center ({center_blue:?}) vs dark background ({corner_bg:?})"
        );

        let green_frame = pollster::block_on(render_offscreen_rgba(
            &offscreen_cfg,
            &mut sm,
            &meshes,
            &green_mat,
            &[],
            CompositorConfig::default(),
        ))
        .unwrap();
        let center_green = green_frame.pixel(32, 32);
        assert!(
            center_green[1] > center_green[2] + 30,
            "expected material swap to render green cube ({center_green:?})"
        );

        let bright_cfg = CompositorConfig {
            exposure: 2.2,
            ..CompositorConfig::default()
        };
        let bright_frame = pollster::block_on(render_offscreen_rgba(
            &offscreen_cfg,
            &mut sm,
            &meshes,
            &green_mat,
            &[],
            bright_cfg,
        ))
        .unwrap();
        assert!(
            bright_frame.mean_luma() > green_frame.mean_luma(),
            "expected higher Compositor exposure to increase rendered luminance"
        );
    }

    #[test]
    fn gpu_region_tint_and_disabled_cutoff_share_the_same_mesh() {
        let mut scene = SceneManager::new("Region tint");
        scene.create_camera("Camera", 1.0);
        let camera = scene.active_camera_mut().unwrap();
        camera.position = Vec3::Z * 3.0;
        camera.target = Vec3::ZERO;
        assert!(scene.set_lights_packed(&[0., 0., -1., 1., 1., 1., 2., 0.]));
        let node = scene
            .create_scene_node(scene.root_scene_node(), "Node")
            .unwrap();
        let cube = scene.create_entity("Cube", MeshId(0), MaterialId(0));
        scene.attach_entity_to_node(cube, node).unwrap();
        let config = RenderConfig {
            width: 64,
            height: 64,
            ..Default::default()
        };
        // The default vertex RGB (1, 1, 1) selects the midpoint of the soft
        // edge of region 1 when its cutoff is 1. Other regions stay red.
        let meshes = [MeshData::unit_cube("Cube")];
        for cutoff in [0., 1.] {
            let mut regions = [[1., 0., 0., 1.]; 4];
            regions[0] = [0., 2., 0., cutoff];
            let frame = pollster::block_on(render_offscreen_rgba(
                &config,
                &mut scene,
                &meshes,
                &[PbrMaterial {
                    base_color: [0., 0., 0., 1.],
                    regions: Some(regions),
                    ..Default::default()
                }],
                &[],
                CompositorConfig::default(),
            ));
            let frame = match frame {
                Err(_) if std::env::var_os("OGRE_REQUIRE_GPU_TESTS").is_none() => return,
                result => result.unwrap(),
            };
            let pixel = frame.pixel(32, 32);
            if cutoff == 0. {
                assert!(
                    pixel[1].abs_diff(pixel[0]) < 10,
                    "expected neutral, got {pixel:?}"
                );
            } else {
                assert!(
                    pixel[1] > pixel[0].saturating_add(30),
                    "expected green, got {pixel:?}"
                );
            }
        }
    }

    #[test]
    fn shifted_lens_renders_the_picked_cube_at_the_same_pixel() {
        let mut scene = SceneManager::new("Shifted lens");
        scene.create_camera("Camera", 1.0);
        let camera = scene.active_camera_mut().unwrap();
        camera.position = Vec3::Z * 4.0;
        assert!(camera.set_perspective(1.0, 0.05, 5.0, [0.75, 0.5]));
        assert!(scene.set_lights_packed(&[0., 0., -1., 1., 1., 1., 2., 0.]));
        let node = scene
            .create_scene_node(scene.root_scene_node(), "Node")
            .unwrap();
        let cube = scene.create_entity("Cube", MeshId(0), MaterialId(0));
        scene.attach_entity_to_node(cube, node).unwrap();
        let config = RenderConfig {
            width: 128,
            height: 64,
            ..Default::default()
        };
        let frame = pollster::block_on(render_offscreen_rgba(
            &config,
            &mut scene,
            &[MeshData::unit_cube("Cube")],
            &[PbrMaterial {
                base_color: [0.03, 0.9, 0.04, 1.],
                ..Default::default()
            }],
            &[],
            CompositorConfig::default(),
        ));
        let frame = match frame {
            Err(_) if std::env::var_os("OGRE_REQUIRE_GPU_TESTS").is_none() => return,
            result => result.unwrap(),
        };
        let pixel = frame.pixel(112, 16);
        assert!(
            pixel[1] > pixel[0].saturating_add(30),
            "expected green at shifted centre, got {pixel:?}"
        );
        assert_eq!(
            scene.pick_entity_at_screen(0.875, 0.25).unwrap().entity,
            cube
        );
        assert!(scene.pick_entity_at_screen(0.5, 0.5).is_none());

        // Clearing the direct lights must not reintroduce the startup fallback.
        assert!(scene.set_lights_packed(&[]));
        scene.set_ambient_light(Vec3::ZERO);
        let dark = pollster::block_on(render_offscreen_rgba(
            &config,
            &mut scene,
            &[MeshData::unit_cube("Cube")],
            &[PbrMaterial::default()],
            &[],
            CompositorConfig {
                ibl_intensity: 0.0,
                ..Default::default()
            },
        ))
        .unwrap()
        .pixel(112, 16);
        assert!(dark[..3].iter().all(|&v| v <= 2), "unlit pixel {dark:?}");
    }

    #[test]
    fn gpu_packed_orm_matches_linear_material_factors() {
        let mut sm = SceneManager::new("Linear ORM");
        sm.create_camera("Camera", 1.);
        sm.active_camera_mut().unwrap().position = Vec3::Z * 3.;
        sm.create_light(Light::directional("Key", Vec3::NEG_Z, Vec3::ONE, 1.));
        let node = sm.create_scene_node(sm.root_scene_node(), "Model").unwrap();
        let cube = sm.create_entity("Cube", MeshId(0), MaterialId(0));
        sm.attach_entity_to_node(cube, node).unwrap();
        let mesh = [MeshData::unit_cube("Cube")];
        let cfg = RenderConfig {
            width: 64,
            height: 64,
            ..Default::default()
        };
        let mut render = |mapped: bool, ao: u8, metallic: u8, roughness: u8| {
            let material = PbrMaterial {
                base_color: [0.5, 0.15, 0.04, 1.],
                metallic: if mapped {
                    1.
                } else {
                    f32::from(metallic) / 255.
                },
                roughness: if mapped {
                    1.
                } else {
                    f32::from(roughness) / 255.
                },
                metallic_roughness_texture: mapped.then_some(0),
                occlusion_texture: mapped.then_some(0),
                ..Default::default()
            };
            let texture = TextureData::solid_rgba("ORM", [ao, roughness, metallic, 255], false);
            sm.set_ambient_light(Vec3::splat(0.6));
            pollster::block_on(render_offscreen_rgba(
                &cfg,
                &mut sm,
                &mesh,
                &[material],
                &[texture],
                CompositorConfig {
                    ibl_intensity: 0.,
                    ..Default::default()
                },
            ))
            .map(|frame| frame.pixel(32, 32))
        };
        let scalar = match render(false, 255, 73, 172) {
            Err(_) if std::env::var_os("OGRE_REQUIRE_GPU_TESTS").is_none() => return,
            result => result.unwrap(),
        };
        let packed = render(true, 255, 73, 172).unwrap();
        assert!(packed.iter().zip(scalar).all(|(x, y)| x.abs_diff(y) <= 2));
        let occluded = render(true, 0, 73, 172).unwrap();
        assert!(packed[0] > occluded[0] + 5, "{packed:?} vs {occluded:?}");
    }

    #[test]
    fn gpu_preserves_shading_when_switching_model_units() {
        let mut sm = SceneManager::new("Scaled normals");
        sm.create_camera("Cam", 1.0);
        sm.active_camera_mut().unwrap().position = Vec3::Z * 3.;
        sm.create_light(Light::directional("Key", Vec3::NEG_Z, Vec3::ONE, 1.));
        let node = sm.create_scene_node(sm.root_scene_node(), "Model").unwrap();
        let entity = sm.create_entity("Cube", MeshId(0), MaterialId(0));
        sm.attach_entity_to_node(entity, node).unwrap();
        let cfg = RenderConfig {
            width: 64,
            height: 64,
            ..Default::default()
        };
        let mut render = |scale: f32| {
            let mut cube = MeshData::unit_cube("Cube");
            for vertex in &mut cube.vertices {
                for x in &mut vertex.position {
                    *x /= scale;
                }
            }
            sm.nodes_mut().set_scale(node, Vec3::splat(scale)).unwrap();
            pollster::block_on(render_offscreen_rgba(
                &cfg,
                &mut sm,
                &[cube],
                &[PbrMaterial {
                    base_color: [0.05, 0.8, 0.1, 1.],
                    ..Default::default()
                }],
                &[],
                CompositorConfig::default(),
            ))
            .map(|frame| frame.pixel(32, 32))
        };
        let reference = match render(1.) {
            Err(_) if std::env::var_os("OGRE_REQUIRE_GPU_TESTS").is_none() => return,
            result => result.unwrap(),
        };
        assert!(reference[1] > reference[0] + 30);
        for scale in [0.01, 0.006] {
            let pixel = render(scale).unwrap();
            assert!(
                pixel.iter().zip(reference).all(|(a, b)| a.abs_diff(b) <= 2),
                "scale={scale} got {pixel:?}, expected {reference:?}"
            );
        }
    }

    #[test]
    fn gpu_skinning_pixel_regression_deforms_beam_on_gpu() {
        let mut sm = SceneManager::new("SkinRegressionScene");
        sm.create_camera("Cam", 1.0);
        if let Some(cam) = sm.active_camera_mut() {
            cam.position = Vec3::new(0.0, 1.2, 5.2);
            cam.target = Vec3::new(0.0, 1.2, 0.0);
        }
        sm.create_light(Light::directional(
            "Key",
            Vec3::new(-0.3, -0.7, -0.6),
            Vec3::ONE,
            2.2,
        ));
        let root = sm.root_scene_node();
        let node = sm.create_scene_node(root, "SkinnedBeam").unwrap();
        let entity = sm.create_entity("BeamEntity", MeshId(0), MaterialId(0));
        sm.set_entity_skin(entity, Some(1)).unwrap();
        sm.attach_entity_to_node(entity, node).unwrap();

        let meshes = vec![MeshData::skinned_beam("TestBeam", 8)];
        let materials = vec![PbrMaterial {
            name: "CyanSkin".to_string(),
            base_color: [0.15, 0.85, 0.95, 1.0],
            roughness: 0.35,
            ..PbrMaterial::default()
        }];
        let (skeleton, clips) = ogre_assets::Skeleton::procedural_wave_rig();
        let rest_mats = skeleton.evaluate_skin_matrices(None, 0.0);
        let bent_mats = skeleton.evaluate_skin_matrices(Some(&clips[0]), 1.0);

        let cfg = RenderConfig {
            width: 64,
            height: 64,
            clear_color: [0.02, 0.02, 0.04, 1.0],
            ..RenderConfig::default()
        };

        let rest_frame = match pollster::block_on(render_offscreen_rgba_skinned(
            &cfg,
            &mut sm,
            &meshes,
            &materials,
            &[],
            CompositorConfig::default(),
            &rest_mats,
        )) {
            Ok(f) => f,
            Err(err) => {
                if std::env::var_os("OGRE_REQUIRE_GPU_TESTS").is_some() {
                    panic!("OGRE_REQUIRE_GPU_TESTS=1 set, but GPU skinning render failed: {err}");
                }
                return;
            }
        };
        let bent_frame = pollster::block_on(render_offscreen_rgba_skinned(
            &cfg,
            &mut sm,
            &meshes,
            &materials,
            &[],
            CompositorConfig::default(),
            &bent_mats,
        ))
        .unwrap();

        let diff_pixels: usize = rest_frame
            .rgba
            .chunks_exact(4)
            .zip(bent_frame.rgba.chunks_exact(4))
            .filter(|(a, b)| {
                a[0].abs_diff(b[0]) > 25 || a[1].abs_diff(b[1]) > 25 || a[2].abs_diff(b[2]) > 25
            })
            .count();
        assert!(
            diff_pixels > 40,
            "expected GPU skeletal bending to visibly deform the beam (changed pixels: {diff_pixels})"
        );
    }

    #[test]
    fn gpu_v04_csm_clearcoat_and_morph_regression() {
        let mut sm = SceneManager::new("V04Regression");
        sm.create_camera("Cam", 1.0);
        if let Some(cam) = sm.active_camera_mut() {
            cam.position = Vec3::new(0.0, 0.8, 3.6);
            cam.target = Vec3::ZERO;
        }
        sm.create_light(Light::directional(
            "Sun",
            Vec3::new(-0.2, -0.5, -0.8),
            Vec3::ONE,
            2.6,
        ));
        let root = sm.root_scene_node();
        let node = sm.create_scene_node(root, "MorphProp").unwrap();
        let ent = sm.create_entity("Cube", MeshId(0), MaterialId(0));
        sm.attach_entity_to_node(ent, node).unwrap();

        let base_mesh = MeshData::morphed_cube("MorphCube");
        let morphed_mesh = base_mesh.evaluate_morphed(&[1.0]);

        let matte_mat = vec![PbrMaterial {
            name: "Matte".to_string(),
            base_color: [0.25, 0.25, 0.35, 1.0],
            roughness: 0.85,
            clearcoat: 0.0,
            ..PbrMaterial::default()
        }];
        let clearcoat_mat = vec![PbrMaterial {
            name: "CarPaint".to_string(),
            base_color: [0.25, 0.25, 0.35, 1.0],
            roughness: 0.85,
            clearcoat: 1.0,
            clearcoat_roughness: 0.08,
            ..PbrMaterial::default()
        }];

        let cfg = RenderConfig {
            width: 64,
            height: 64,
            clear_color: [0.02, 0.02, 0.04, 1.0],
            ..RenderConfig::default()
        };

        let matte_frame = match pollster::block_on(render_offscreen_rgba(
            &cfg,
            &mut sm,
            &[base_mesh],
            &matte_mat,
            &[],
            CompositorConfig::default(),
        )) {
            Ok(f) => f,
            Err(err) => {
                if std::env::var_os("OGRE_REQUIRE_GPU_TESTS").is_some() {
                    panic!("OGRE_REQUIRE_GPU_TESTS=1 set, but GPU clearcoat/morph render failed: {err}");
                }
                return;
            }
        };
        let coat_frame = pollster::block_on(render_offscreen_rgba(
            &cfg,
            &mut sm,
            &[morphed_mesh],
            &clearcoat_mat,
            &[],
            CompositorConfig::default(),
        ))
        .unwrap();

        assert!(
            coat_frame.mean_luma() > matte_frame.mean_luma() + 1.0,
            "expected clearcoat + morphed larger silhouette to increase luminance ({} vs {})",
            coat_frame.mean_luma(),
            matte_frame.mean_luma()
        );
    }

    #[test]
    fn gpu_v06_multi_skeleton_independent_deformation() {
        let mut sm = SceneManager::new("MultiSkinTest");
        sm.create_camera("Cam", 1.0);
        if let Some(cam) = sm.active_camera_mut() {
            cam.position = Vec3::new(0.0, 1.2, 6.0);
            cam.target = Vec3::new(0.0, 1.2, 0.0);
        }
        sm.create_light(Light::directional(
            "Sun",
            Vec3::new(-0.2, -0.6, -0.7),
            Vec3::ONE,
            2.2,
        ));
        let root = sm.root_scene_node();

        let left_node = sm.create_scene_node(root, "LeftChar").unwrap();
        sm.nodes_mut()
            .set_position(left_node, Vec3::new(-1.2, 0.0, 0.0))
            .unwrap();
        let left_ent = sm.create_entity("LeftBeam", MeshId(0), MaterialId(0));
        sm.set_entity_skin(left_ent, Some(1)).unwrap();
        sm.attach_entity_to_node(left_ent, left_node).unwrap();

        let right_node = sm.create_scene_node(root, "RightChar").unwrap();
        sm.nodes_mut()
            .set_position(right_node, Vec3::new(1.2, 0.0, 0.0))
            .unwrap();
        let right_ent = sm.create_entity("RightBeam", MeshId(0), MaterialId(0));
        sm.set_entity_skin(right_ent, Some(2)).unwrap();
        sm.attach_entity_to_node(right_ent, right_node).unwrap();

        let meshes = vec![MeshData::skinned_beam("CharBeam", 8)];
        let materials = vec![PbrMaterial {
            name: "MultiSkinCyan".to_string(),
            base_color: [0.2, 0.85, 0.9, 1.0],
            roughness: 0.35,
            ..PbrMaterial::default()
        }];

        let (skel, clips) = ogre_assets::Skeleton::procedural_wave_rig();
        let pose_left = skel.evaluate_skin_matrices(Some(&clips[0]), 0.0);
        let pose_right = skel.evaluate_skin_matrices(Some(&clips[0]), 1.0);

        let cfg = RenderConfig {
            width: 64,
            height: 64,
            clear_color: [0.02, 0.02, 0.04, 1.0],
            ..RenderConfig::default()
        };

        let same_pose_frame = match pollster::block_on(render_offscreen_rgba_multi_skin(
            &cfg,
            &mut sm,
            &meshes,
            &materials,
            &[],
            CompositorConfig::default(),
            &[pose_left.clone(), pose_left.clone()],
        )) {
            Ok(f) => f,
            Err(err) => {
                if std::env::var_os("OGRE_REQUIRE_GPU_TESTS").is_some() {
                    panic!("OGRE_REQUIRE_GPU_TESTS=1 set, but GPU multi-skin render failed: {err}");
                }
                return;
            }
        };
        let split_pose_frame = pollster::block_on(render_offscreen_rgba_multi_skin(
            &cfg,
            &mut sm,
            &meshes,
            &materials,
            &[],
            CompositorConfig::default(),
            &[pose_left, pose_right],
        ))
        .unwrap();

        // Right half (x >= 32) must change substantially while left half (x < 32) stays identical!
        let mut left_diff = 0usize;
        let mut right_diff = 0usize;
        for y in 0..64 {
            for x in 0..64 {
                let a = same_pose_frame.pixel(x, y);
                let b = split_pose_frame.pixel(x, y);
                let changed = a[0].abs_diff(b[0]) > 20
                    || a[1].abs_diff(b[1]) > 20
                    || a[2].abs_diff(b[2]) > 20;
                if changed {
                    if x < 32 {
                        left_diff += 1;
                    } else {
                        right_diff += 1;
                    }
                }
            }
        }
        assert!(
            right_diff > 20,
            "expected right skeleton (slot 2) to deform independently (right_diff={right_diff})"
        );
        assert!(
            left_diff < 5,
            "expected left skeleton (slot 1) to stay unaffected (left_diff={left_diff})"
        );
    }

    #[test]
    fn gpu_v12_skybox_kawase_bloom_msaa4_and_spot_shadow_visual_regression() {
        use ogre_assets::{MeshData, PbrMaterial, TextureData, TextureTransform};
        use ogre_core::{Light, LightType, MaterialId, MeshId, Vec3};

        let mut sm = SceneManager::new("V12VisualSuite");
        let cam = sm.create_camera("Cam", 1.0);
        if let Ok(c) = sm.camera_mut(cam) {
            c.position = Vec3::new(0.0, 2.2, 4.5);
            c.target = Vec3::new(0.0, 0.0, 0.0);
        }
        sm.set_ambient_light(Vec3::splat(0.02));
        // Primary spot light shining downward onto the floor, with a floating caster blocking center.
        sm.create_light(Light {
            name: "SpotKey".to_string(),
            light_type: LightType::Spot {
                range: 14.0,
                inner_angle_rad: 0.35,
                outer_angle_rad: 0.72,
            },
            position: Vec3::new(0.0, 4.2, 0.0),
            direction: Vec3::NEG_Y,
            color: Vec3::new(1.0, 0.96, 0.9),
            intensity: 14.0,
        });

        let root = sm.root_scene_node();
        let floor = sm.create_scene_node(root, "Floor").unwrap();
        let _ = sm
            .nodes_mut()
            .set_position(floor, Vec3::new(0.0, -0.6, 0.0));
        let _ = sm.nodes_mut().set_scale(floor, Vec3::new(6.0, 0.2, 6.0));
        let floor_ent = sm.create_entity("FloorEnt", MeshId(0), MaterialId(0));
        let _ = sm.set_entity_cast_shadows(floor_ent, false);
        let _ = sm.attach_entity_to_node(floor_ent, floor);

        let caster = sm.create_scene_node(root, "SpotOccluder").unwrap();
        let _ = sm
            .nodes_mut()
            .set_position(caster, Vec3::new(0.0, 1.35, 0.0));
        let _ = sm.nodes_mut().set_scale(caster, Vec3::new(1.1, 0.3, 1.1));
        let caster_ent = sm.create_entity("CasterEnt", MeshId(0), MaterialId(1));
        let _ = sm.attach_entity_to_node(caster_ent, caster);

        let meshes = vec![MeshData::unit_cube("Box")];
        let materials = vec![
            PbrMaterial {
                name: "MatteFloor".to_string(),
                base_color: [0.85, 0.85, 0.85, 1.0],
                roughness: 0.85,
                ..PbrMaterial::default()
            },
            PbrMaterial {
                name: "GlowingOccluder".to_string(),
                base_color: [0.2, 0.2, 0.2, 1.0],
                emissive: [4.0, 2.5, 1.0],
                roughness: 0.3,
                ..PbrMaterial::default()
            },
        ];

        let cfg = RenderConfig {
            width: 64,
            height: 64,
            clear_color: [0.0, 0.0, 0.0, 1.0],
            ..RenderConfig::default()
        };

        let base_comp = CompositorConfig {
            shadows_enabled: true,
            skybox_enabled: false,
            bloom_intensity: 0.0,
            ibl_intensity: 0.05,
            msaa_samples: 1,
            ..CompositorConfig::default()
        };
        let shadowed = match pollster::block_on(render_offscreen_rgba(
            &cfg,
            &mut sm,
            &meshes,
            &materials,
            &[],
            base_comp,
        )) {
            Ok(f) => f,
            Err(err) => {
                if std::env::var_os("OGRE_REQUIRE_GPU_TESTS").is_some() {
                    panic!("OGRE_REQUIRE_GPU_TESTS=1 set, but v1.2 GPU render failed: {err}");
                }
                return;
            }
        };

        // 1. Spot shadow toggle must brighten the occluded center floor patch when shadows are disabled.
        let unshadowed = pollster::block_on(render_offscreen_rgba(
            &cfg,
            &mut sm,
            &meshes,
            &materials,
            &[],
            CompositorConfig {
                shadows_enabled: false,
                ..base_comp
            },
        ))
        .unwrap();
        let center_shadow = shadowed.pixel(32, 42);
        let center_lit = unshadowed.pixel(32, 42);
        let luma_s =
            u32::from(center_shadow[0]) + u32::from(center_shadow[1]) + u32::from(center_shadow[2]);
        let luma_u = u32::from(center_lit[0]) + u32::from(center_lit[1]) + u32::from(center_lit[2]);
        assert!(
            luma_u > luma_s + 25,
            "expected spot shadow to darken occluded floor center (shadowed={center_shadow:?}, unshadowed={center_lit:?})"
        );

        // 2. HDRI Skybox must illuminate the empty top corner pixels above the scene.
        let with_skybox = pollster::block_on(render_offscreen_rgba(
            &cfg,
            &mut sm,
            &meshes,
            &materials,
            &[],
            CompositorConfig {
                skybox_enabled: true,
                skybox_roughness: 0.1,
                ..base_comp
            },
        ))
        .unwrap();
        let sky_off = shadowed.pixel(2, 2);
        let sky_on = with_skybox.pixel(2, 2);
        assert!(
            u32::from(sky_on[0]) + u32::from(sky_on[1]) + u32::from(sky_on[2])
                > u32::from(sky_off[0]) + u32::from(sky_off[1]) + u32::from(sky_off[2]) + 30,
            "expected HDRI skybox to illuminate background corner (off={sky_off:?}, on={sky_on:?})"
        );

        // 3. Kawase Bloom must increase total luminance around the HDR emissive occluder.
        let with_bloom = pollster::block_on(render_offscreen_rgba(
            &cfg,
            &mut sm,
            &meshes,
            &materials,
            &[],
            CompositorConfig {
                bloom_intensity: 0.85,
                ..base_comp
            },
        ))
        .unwrap();
        assert!(
            with_bloom.mean_luma() > shadowed.mean_luma() + 1.0,
            "expected Kawase bloom to add glow (no_bloom={}, bloom={})",
            shadowed.mean_luma(),
            with_bloom.mean_luma()
        );

        // 4. MSAA 4x + Skybox + Kawase Bloom golden repeatability via SSIM.
        let full_comp = CompositorConfig {
            shadows_enabled: true,
            skybox_enabled: true,
            skybox_roughness: 0.15,
            bloom_intensity: 0.35,
            msaa_samples: 4,
            ..CompositorConfig::default()
        };
        let msaa_a = pollster::block_on(render_offscreen_rgba(
            &cfg,
            &mut sm,
            &meshes,
            &materials,
            &[],
            full_comp,
        ))
        .unwrap();
        let msaa_b = pollster::block_on(render_offscreen_rgba(
            &cfg,
            &mut sm,
            &meshes,
            &materials,
            &[],
            full_comp,
        ))
        .unwrap();
        let repeat_ssim = msaa_a.ssim_rgb(&msaa_b);
        assert!(
            repeat_ssim > 0.999,
            "expected deterministic MSAA 4x golden repeatability (ssim={repeat_ssim})"
        );
        // SSIM between skybox-enabled and skybox-disabled frames must reflect structural divergence.
        assert!(
            shadowed.ssim_rgb(&with_skybox) < 0.92,
            "expected SSIM to detect skybox change (ssim={})",
            shadowed.ssim_rgb(&with_skybox)
        );

        // 5. KHR_materials_unlit + KHR_texture_transform + explicit TANGENT GPU verification.
        let mut ext_scene = SceneManager::new("GltfExtScene");
        let ext_cam = ext_scene.create_camera("ExtCam", 1.0);
        if let Ok(c) = ext_scene.camera_mut(ext_cam) {
            c.position = Vec3::new(0.0, 0.0, 2.2);
            c.target = Vec3::ZERO;
        }
        ext_scene.set_ambient_light(Vec3::ZERO);
        let _ = ext_scene.set_lights_packed(&[]);
        let ext_root = ext_scene.root_scene_node();
        let n_box = ext_scene.create_scene_node(ext_root, "Quad").unwrap();
        let e_box = ext_scene.create_entity("QuadEnt", MeshId(0), MaterialId(0));
        let _ = ext_scene.attach_entity_to_node(e_box, n_box);

        let mut tan_cube = MeshData::unit_cube("TanCube");
        tan_cube.tangents = vec![[1.0, 0.0, 0.0, 1.0]; tan_cube.vertices.len()];
        let checker = TextureData::procedural_checkerboard(
            "HalfSplit",
            8,
            2,
            [255, 20, 20, 255],
            [20, 20, 255, 255],
        );

        let unlit_mat_a = vec![PbrMaterial {
            name: "UnlitA".to_string(),
            base_color: [1.0, 1.0, 1.0, 1.0],
            unlit: true,
            base_color_texture: Some(0),
            base_color_uv_transform: TextureTransform::default(),
            ..PbrMaterial::default()
        }];
        let unlit_mat_shifted = vec![PbrMaterial {
            base_color_uv_transform: TextureTransform {
                offset: [0.5, 0.0],
                rotation: 0.0,
                scale: [1.0, 1.0],
            },
            ..unlit_mat_a[0].clone()
        }];

        let unlit_a = pollster::block_on(render_offscreen_rgba(
            &cfg,
            &mut ext_scene,
            std::slice::from_ref(&tan_cube),
            &unlit_mat_a,
            std::slice::from_ref(&checker),
            CompositorConfig {
                shadows_enabled: false,
                bloom_intensity: 0.0,
                ibl_intensity: 0.0,
                tone_mapping_enabled: false,
                fxaa_enabled: false,
                ..CompositorConfig::default()
            },
        ))
        .unwrap();
        let unlit_shifted = pollster::block_on(render_offscreen_rgba(
            &cfg,
            &mut ext_scene,
            &[tan_cube],
            &unlit_mat_shifted,
            &[checker],
            CompositorConfig {
                shadows_enabled: false,
                bloom_intensity: 0.0,
                ibl_intensity: 0.0,
                tone_mapping_enabled: false,
                fxaa_enabled: false,
                ..CompositorConfig::default()
            },
        ))
        .unwrap();
        // With zero lights and zero IBL, KHR_materials_unlit must still render bright texture colors.
        let p_a = unlit_a.pixel(24, 24);
        let p_b = unlit_shifted.pixel(24, 24);
        assert!(
            u32::from(p_a[0]).max(u32::from(p_a[2])) > 180,
            "expected KHR_materials_unlit to remain bright with 0 lights (pixel={p_a:?})"
        );
        // Shifting UV offset by +0.5 swaps red/blue checkerboard quadrant at the sampled pixel.
        assert!(
            (p_a[0] > p_a[2]) != (p_b[0] > p_b[2]),
            "expected KHR_texture_transform offset +0.5 to swap red/blue cells (a={p_a:?}, b={p_b:?})"
        );
    }
}
