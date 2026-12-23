use crate::compositor::EnvironmentPreset;
use crate::error::RenderError;
use std::f32::consts::PI;

pub const IBL_ENV_WIDTH: u32 = 128;
pub const IBL_ENV_HEIGHT: u32 = 64;
pub const IBL_MIP_LEVELS: u32 = 5;
pub const IBL_HDR_MAX_SCALE: f32 = 4.0;
pub const BRDF_LUT_SIZE: u32 = 64;
/// Default maximum decoded RGB f32 buffer size for a single `.hdr` import (64 MiB).
/// Accommodates standard 2048×1024 (24 MiB) and 4096×1024 (48 MiB) HDRIs while preventing
/// untrusted 8K headers from exhausting browser WASM or mobile RAM.
pub const DEFAULT_HDR_MAX_DECODED_BYTES: usize = 64 * 1024 * 1024;

/// Decoded linear floating-point Equirectangular HDR image.
#[derive(Debug, Clone)]
pub struct HdrImage {
    pub width: u32,
    pub height: u32,
    /// Linear RGB pixels (`width * height`).
    pub pixels: Vec<[f32; 3]>,
}

/// Parses a Radiance RGBE `.hdr` image using [`DEFAULT_HDR_MAX_DECODED_BYTES`] as the decoded
/// pixel-buffer budget (supports both RLE-compressed and uncompressed scanlines).
pub fn parse_radiance_hdr(bytes: &[u8]) -> Result<HdrImage, RenderError> {
    parse_radiance_hdr_with_budget(bytes, DEFAULT_HDR_MAX_DECODED_BYTES)
}

/// Parses a Radiance RGBE `.hdr` image while enforcing an explicit `max_decoded_bytes` budget
/// and validating scanline integrity before allocating the decoded floating-point pixel buffer.
pub fn parse_radiance_hdr_with_budget(
    bytes: &[u8],
    max_decoded_bytes: usize,
) -> Result<HdrImage, RenderError> {
    if bytes.len() < 16 {
        return Err(RenderError::SurfaceError(
            "HDR buffer too short".to_string(),
        ));
    }

    // Locate end of header (blank line `\n\n` or `\r\n\r\n`).
    let mut pos = 0usize;
    let mut found_header_end = false;
    while pos + 1 < bytes.len() {
        if bytes[pos] == b'\n' && bytes[pos + 1] == b'\n' {
            pos += 2;
            found_header_end = true;
            break;
        }
        if pos + 3 < bytes.len()
            && bytes[pos] == b'\r'
            && bytes[pos + 1] == b'\n'
            && bytes[pos + 2] == b'\r'
            && bytes[pos + 3] == b'\n'
        {
            pos += 4;
            found_header_end = true;
            break;
        }
        pos += 1;
    }
    if !found_header_end {
        return Err(RenderError::SurfaceError(
            "missing Radiance HDR header terminator".to_string(),
        ));
    }

    let header_str = std::str::from_utf8(&bytes[..pos]).unwrap_or("");
    if !header_str.starts_with("#?RADIANCE") && !header_str.starts_with("#?RGBE") {
        return Err(RenderError::SurfaceError(
            "invalid Radiance HDR magic header".to_string(),
        ));
    }

    // Parse resolution line (e.g., `-Y 64 +X 128`).
    let res_start = pos;
    while pos < bytes.len() && bytes[pos] != b'\n' {
        pos += 1;
    }
    if pos >= bytes.len() {
        return Err(RenderError::SurfaceError(
            "missing HDR resolution line".to_string(),
        ));
    }
    let res_line = std::str::from_utf8(&bytes[res_start..pos])
        .unwrap_or("")
        .trim();
    pos += 1;

    let parts: Vec<&str> = res_line.split_whitespace().collect();
    if parts.len() != 4 {
        return Err(RenderError::SurfaceError(format!(
            "invalid HDR resolution line: {res_line}"
        )));
    }
    let flip_y = match (parts[0], parts[2]) {
        ("-Y", "+X") => false,
        ("+Y", "+X") => true,
        _ => {
            return Err(RenderError::SurfaceError(format!(
                "unsupported HDR resolution orientation: {res_line}"
            )));
        }
    };
    let height: u32 = parts[1]
        .parse()
        .map_err(|_| RenderError::SurfaceError("invalid HDR height".to_string()))?;
    let width: u32 = parts[3]
        .parse()
        .map_err(|_| RenderError::SurfaceError("invalid HDR width".to_string()))?;
    if width == 0 || height == 0 || width > 8192 || height > 4096 {
        return Err(RenderError::SurfaceError(
            "HDR dimensions out of supported range".to_string(),
        ));
    }

    let pixel_count = (width as usize)
        .checked_mul(height as usize)
        .ok_or_else(|| RenderError::SurfaceError("HDR pixel count overflow".to_string()))?;
    let decoded_bytes = pixel_count
        .checked_mul(std::mem::size_of::<[f32; 3]>())
        .ok_or_else(|| RenderError::SurfaceError("HDR decoded byte size overflow".to_string()))?;
    if decoded_bytes > max_decoded_bytes {
        return Err(RenderError::SurfaceError(format!(
            "HDR decoded size ({decoded_bytes} bytes for {width}x{height}) exceeds configured budget ({max_decoded_bytes} bytes)"
        )));
    }

    // Feasibility lower-bound check before allocating any pixel or scanline buffers.
    // Every new-RLE scanline requires 4 header bytes plus at least 2 bytes per 127-pixel run across
    // 4 channels; uncompressed scanlines require `width * 4` bytes.
    let width_usize = width as usize;
    let height_usize = height as usize;
    let uncompressed_line_bytes = width_usize
        .checked_mul(4)
        .ok_or_else(|| RenderError::SurfaceError("HDR scanline size overflow".to_string()))?;
    let min_bytes_per_scanline = if (8..=0x7fff).contains(&width) {
        let min_rle_per_channel = width_usize.div_ceil(127).saturating_mul(2);
        let min_rle_line = 4usize.saturating_add(min_rle_per_channel.saturating_mul(4));
        uncompressed_line_bytes.min(min_rle_line)
    } else {
        uncompressed_line_bytes
    };
    let min_payload_bytes = height_usize.saturating_mul(min_bytes_per_scanline);
    let remaining_bytes = bytes.len().saturating_sub(pos);
    if remaining_bytes < min_payload_bytes {
        return Err(RenderError::SurfaceError(format!(
            "truncated HDR pixel payload ({remaining_bytes} bytes available, minimum {min_payload_bytes} required for {width}x{height})"
        )));
    }

    // Zero-allocation scanline validation pass: verify the entire RLE/raw stream before allocating
    // the full `pixels` buffer so truncated or corrupt payloads never grow WASM linear memory.
    validate_hdr_scanlines(bytes, pos, width, height)?;

    let mut pixels: Vec<[f32; 3]> = Vec::new();
    pixels.try_reserve_exact(pixel_count).map_err(|_| {
        RenderError::SurfaceError(format!(
            "failed to allocate HDR pixel buffer ({decoded_bytes} bytes)"
        ))
    })?;
    pixels.resize(pixel_count, [0.0f32; 3]);

    let mut scanline: Vec<u8> = Vec::new();
    scanline
        .try_reserve_exact(uncompressed_line_bytes)
        .map_err(|_| RenderError::SurfaceError("failed to allocate HDR scanline".to_string()))?;
    scanline.resize(uncompressed_line_bytes, 0u8);

    for y in 0..height_usize {
        let is_new_rle = bytes[pos] == 2
            && bytes[pos + 1] == 2
            && ((u16::from(bytes[pos + 2]) << 8) | u16::from(bytes[pos + 3])) == width as u16;

        if is_new_rle && (8..=0x7fff).contains(&width) {
            pos += 4;
            for ch in 0..4usize {
                let mut x = 0usize;
                while x < width_usize {
                    let code = bytes[pos];
                    pos += 1;
                    if code > 128 {
                        let count = (code - 128) as usize;
                        let val = bytes[pos];
                        pos += 1;
                        for k in 0..count {
                            scanline[(x + k) * 4 + ch] = val;
                        }
                        x += count;
                    } else {
                        let count = code as usize;
                        for k in 0..count {
                            scanline[(x + k) * 4 + ch] = bytes[pos + k];
                        }
                        pos += count;
                        x += count;
                    }
                }
            }
        } else {
            scanline.copy_from_slice(&bytes[pos..pos + uncompressed_line_bytes]);
            pos += uncompressed_line_bytes;
        }

        let dst_y = if flip_y { (height_usize - 1) - y } else { y };
        for x in 0..width_usize {
            let r = scanline[x * 4];
            let g = scanline[x * 4 + 1];
            let b = scanline[x * 4 + 2];
            let e = scanline[x * 4 + 3];
            pixels[dst_y * width_usize + x] = rgbe_to_linear(r, g, b, e);
        }
    }

    Ok(HdrImage {
        width,
        height,
        pixels,
    })
}

fn validate_hdr_scanlines(
    bytes: &[u8],
    mut pos: usize,
    width: u32,
    height: u32,
) -> Result<(), RenderError> {
    let width_usize = width as usize;
    let uncompressed_line_bytes = width_usize
        .checked_mul(4)
        .ok_or_else(|| RenderError::SurfaceError("HDR scanline size overflow".to_string()))?;

    for _ in 0..height as usize {
        if pos + 4 > bytes.len() {
            return Err(RenderError::SurfaceError(
                "truncated HDR scanline data".to_string(),
            ));
        }

        let is_new_rle = bytes[pos] == 2
            && bytes[pos + 1] == 2
            && ((u16::from(bytes[pos + 2]) << 8) | u16::from(bytes[pos + 3])) == width as u16;

        if is_new_rle && (8..=0x7fff).contains(&width) {
            pos += 4;
            for _ in 0..4usize {
                let mut x = 0usize;
                while x < width_usize {
                    if pos >= bytes.len() {
                        return Err(RenderError::SurfaceError(
                            "truncated HDR RLE stream".to_string(),
                        ));
                    }
                    let code = bytes[pos];
                    pos += 1;
                    if code > 128 {
                        let count = (code - 128) as usize;
                        if pos >= bytes.len() || x + count > width_usize {
                            return Err(RenderError::SurfaceError(
                                "corrupt HDR RLE run".to_string(),
                            ));
                        }
                        pos += 1;
                        x += count;
                    } else {
                        let count = code as usize;
                        if count == 0 || pos + count > bytes.len() || x + count > width_usize {
                            return Err(RenderError::SurfaceError(
                                "corrupt HDR RLE literal".to_string(),
                            ));
                        }
                        pos += count;
                        x += count;
                    }
                }
            }
        } else {
            if pos + uncompressed_line_bytes > bytes.len() {
                return Err(RenderError::SurfaceError(
                    "truncated uncompressed HDR scanline".to_string(),
                ));
            }
            pos += uncompressed_line_bytes;
        }
    }
    Ok(())
}

fn rgbe_to_linear(r: u8, g: u8, b: u8, e: u8) -> [f32; 3] {
    if e == 0 {
        return [0.0, 0.0, 0.0];
    }
    let scale = 2.0f32.powi(i32::from(e) - 128 - 8);
    [
        (f32::from(r) + 0.5) * scale,
        (f32::from(g) + 0.5) * scale,
        (f32::from(b) + 0.5) * scale,
    ]
}

/// Evaluates one of the built-in physically-motivated Equirectangular HDR environments.
pub fn synthesize_preset_hdr(preset: EnvironmentPreset) -> HdrImage {
    let width = IBL_ENV_WIDTH;
    let height = IBL_ENV_HEIGHT;
    let mut pixels = vec![[0.0f32; 3]; (width * height) as usize];

    for y in 0..height {
        let v = (y as f32 + 0.5) / (height as f32);
        let theta = v * PI; // 0 = +Y zenith, PI = -Y nadir
        let sin_t = theta.sin();
        let dy = theta.cos();
        for x in 0..width {
            let u = (x as f32 + 0.5) / (width as f32);
            let phi = (u - 0.5) * 2.0 * PI;
            let dx = sin_t * phi.sin();
            let dz = sin_t * phi.cos();
            pixels[(y * width + x) as usize] = eval_preset_radiance(preset, [dx, dy, dz]);
        }
    }

    HdrImage {
        width,
        height,
        pixels,
    }
}

fn eval_preset_radiance(preset: EnvironmentPreset, dir: [f32; 3]) -> [f32; 3] {
    let t = (dir[1] * 0.5 + 0.5).clamp(0.0, 1.0);
    let smooth = |edge0: f32, edge1: f32, x: f32| -> f32 {
        let s = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
        s * s * (3.0 - 2.0 * s)
    };
    let lerp3 = |a: [f32; 3], b: [f32; 3], f: f32| -> [f32; 3] {
        [
            a[0] + (b[0] - a[0]) * f,
            a[1] + (b[1] - a[1]) * f,
            a[2] + (b[2] - a[2]) * f,
        ]
    };

    match preset {
        EnvironmentPreset::Studio => {
            let sky = [0.46, 0.68, 1.05];
            let horizon = [0.85, 0.88, 0.94];
            let ground = [0.16, 0.15, 0.18];
            let base = lerp3(
                ground,
                lerp3(horizon, sky, smooth(0.45, 1.0, t)),
                smooth(0.0, 0.55, t),
            );
            // Soft overhead key softbox + warm rim panel
            let key_dot = (dir[0] * 0.45 + dir[1] * 0.78 + dir[2] * 0.42).max(0.0);
            let rim_dot = (-dir[0] * 0.68 + dir[1] * 0.35 - dir[2] * 0.64).max(0.0);
            let key = key_dot.powf(18.0) * 1.9;
            let rim = rim_dot.powf(12.0) * 0.9;
            [
                base[0] + key * 1.0 + rim * 0.75,
                base[1] + key * 0.97 + rim * 0.88,
                base[2] + key * 0.92 + rim * 1.05,
            ]
        }
        EnvironmentPreset::Sunset => {
            let sky = [0.26, 0.22, 0.56];
            let horizon = [1.45, 0.60, 0.26];
            let ground = [0.16, 0.10, 0.08];
            let base = lerp3(
                ground,
                lerp3(horizon, sky, smooth(0.46, 1.0, t)),
                smooth(0.0, 0.54, t),
            );
            let sun_dot = (dir[0] * 0.72 + dir[1] * 0.22 + dir[2] * 0.65).max(0.0);
            let sun = sun_dot.powf(32.0) * 2.4;
            [
                base[0] + sun * 1.2,
                base[1] + sun * 0.65,
                base[2] + sun * 0.22,
            ]
        }
        EnvironmentPreset::Night => {
            let sky = [0.06, 0.12, 0.28];
            let horizon = [0.14, 0.24, 0.42];
            let ground = [0.03, 0.04, 0.06];
            let base = lerp3(
                ground,
                lerp3(horizon, sky, smooth(0.45, 1.0, t)),
                smooth(0.0, 0.55, t),
            );
            let moon_dot = (-dir[0] * 0.4 + dir[1] * 0.8 + dir[2] * 0.44).max(0.0);
            let moon = moon_dot.powf(24.0) * 1.1;
            [
                base[0] + moon * 0.65,
                base[1] + moon * 0.82,
                base[2] + moon * 1.15,
            ]
        }
    }
}

/// GPU-ready Split-Sum IBL resources (5-mip prefiltered Equirectangular map + 64x64 GGX BRDF LUT).
pub struct GpuIblResources {
    pub env_texture: wgpu::Texture,
    pub env_view: wgpu::TextureView,
    pub brdf_texture: wgpu::Texture,
    pub brdf_view: wgpu::TextureView,
    pub sampler: wgpu::Sampler,
}

impl GpuIblResources {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, preset: EnvironmentPreset) -> Self {
        let env_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("OgreWM IBL Prefiltered EnvMap"),
            size: wgpu::Extent3d {
                width: IBL_ENV_WIDTH,
                height: IBL_ENV_HEIGHT,
                depth_or_array_layers: 1,
            },
            mip_level_count: IBL_MIP_LEVELS,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let env_view = env_texture.create_view(&wgpu::TextureViewDescriptor::default());

        let brdf_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("OgreWM GGX BRDF Integration LUT"),
            size: wgpu::Extent3d {
                width: BRDF_LUT_SIZE,
                height: BRDF_LUT_SIZE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let brdf_view = brdf_texture.create_view(&wgpu::TextureViewDescriptor::default());

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("OgreWM IBL Trilinear Sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let brdf_bytes = generate_ggx_brdf_lut_rgba8(BRDF_LUT_SIZE);
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &brdf_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &brdf_bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * BRDF_LUT_SIZE),
                rows_per_image: Some(BRDF_LUT_SIZE),
            },
            wgpu::Extent3d {
                width: BRDF_LUT_SIZE,
                height: BRDF_LUT_SIZE,
                depth_or_array_layers: 1,
            },
        );

        let resources = Self {
            env_texture,
            env_view,
            brdf_texture,
            brdf_view,
            sampler,
        };
        resources.upload_preset(queue, preset);
        resources
    }

    pub fn upload_preset(&self, queue: &wgpu::Queue, preset: EnvironmentPreset) {
        let hdr = synthesize_preset_hdr(preset);
        self.upload_hdr_image(queue, &hdr);
    }

    pub fn upload_hdr_image(&self, queue: &wgpu::Queue, hdr: &HdrImage) {
        let mips = build_prefiltered_mips(hdr, IBL_ENV_WIDTH, IBL_ENV_HEIGHT, IBL_MIP_LEVELS);
        for (level, (w, h, rgba)) in mips.into_iter().enumerate() {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.env_texture,
                    mip_level: level as u32,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &rgba,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * w),
                    rows_per_image: Some(h),
                },
                wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
            );
        }
    }
}

/// Resamples `hdr` to `base_w x base_h` and generates roughness-prefiltered mip levels
/// encoded in RGBA8 `[0..IBL_HDR_MAX_SCALE]` for universal WebGL 2 / WebGPU / Mobile filtering.
pub fn build_prefiltered_mips(
    hdr: &HdrImage,
    base_w: u32,
    base_h: u32,
    levels: u32,
) -> Vec<(u32, u32, Vec<u8>)> {
    let mut cur_w = base_w.max(1);
    let mut cur_h = base_h.max(1);
    let mut cur_linear = vec![[0.0f32; 3]; (cur_w * cur_h) as usize];

    let src_valid = hdr.width > 0
        && hdr.height > 0
        && hdr.pixels.len() >= (hdr.width as usize).saturating_mul(hdr.height as usize);
    if src_valid {
        for y in 0..cur_h {
            let sy = ((y as f32 + 0.5) / (cur_h as f32) * (hdr.height as f32))
                .clamp(0.0, (hdr.height - 1) as f32) as u32;
            for x in 0..cur_w {
                let sx = ((x as f32 + 0.5) / (cur_w as f32) * (hdr.width as f32))
                    .clamp(0.0, (hdr.width - 1) as f32) as u32;
                cur_linear[(y * cur_w + x) as usize] = hdr.pixels[(sy * hdr.width + sx) as usize];
            }
        }
    }

    let mut out = Vec::with_capacity(levels as usize);
    for level in 0..levels {
        // Encode current linear level into RGBA8 scaled by IBL_HDR_MAX_SCALE.
        let mut rgba = Vec::with_capacity((cur_w * cur_h * 4) as usize);
        for px in &cur_linear {
            let r = ((px[0] / IBL_HDR_MAX_SCALE).clamp(0.0, 1.0) * 255.0).round() as u8;
            let g = ((px[1] / IBL_HDR_MAX_SCALE).clamp(0.0, 1.0) * 255.0).round() as u8;
            let b = ((px[2] / IBL_HDR_MAX_SCALE).clamp(0.0, 1.0) * 255.0).round() as u8;
            rgba.extend_from_slice(&[r, g, b, 255]);
        }
        out.push((cur_w, cur_h, rgba));

        if level + 1 < levels {
            let next_w = (cur_w / 2).max(1);
            let next_h = (cur_h / 2).max(1);
            // Smooth 3x3 tent-box filter with horizontal wrap-around to simulate GGX lobe broadening.
            let mut next_linear = vec![[0.0f32; 3]; (next_w * next_h) as usize];
            for ny in 0..next_h {
                let cy = (ny * 2).min(cur_h - 1);
                for nx in 0..next_w {
                    let cx = (nx * 2).min(cur_w - 1);
                    let mut acc = [0.0f32; 3];
                    let mut weight_sum = 0.0f32;
                    for ky in -1i32..=1 {
                        let sy = (cy as i32 + ky).clamp(0, (cur_h - 1) as i32) as u32;
                        for kx in -1i32..=1 {
                            let sx = (cx as i32 + kx).rem_euclid(cur_w as i32) as u32;
                            let w = if kx == 0 && ky == 0 {
                                4.0
                            } else if kx == 0 || ky == 0 {
                                2.0
                            } else {
                                1.0
                            };
                            let c = cur_linear[(sy * cur_w + sx) as usize];
                            acc[0] += c[0] * w;
                            acc[1] += c[1] * w;
                            acc[2] += c[2] * w;
                            weight_sum += w;
                        }
                    }
                    next_linear[(ny * next_w + nx) as usize] = [
                        acc[0] / weight_sum,
                        acc[1] / weight_sum,
                        acc[2] / weight_sum,
                    ];
                }
            }
            cur_w = next_w;
            cur_h = next_h;
            cur_linear = next_linear;
        }
    }

    out
}

/// Computes the Epic Games Split-Sum GGX BRDF integration LUT (`R = scale`, `G = bias`).
pub fn generate_ggx_brdf_lut_rgba8(size: u32) -> Vec<u8> {
    let n = size.max(8);
    let mut bytes = Vec::with_capacity((n * n * 4) as usize);
    const SAMPLE_COUNT: u32 = 32;

    for y in 0..n {
        let roughness = ((y as f32 + 0.5) / (n as f32)).clamp(0.02, 1.0);
        for x in 0..n {
            let ndotv = ((x as f32 + 0.5) / (n as f32)).clamp(0.001, 1.0);
            let (scale, bias) = integrate_brdf_ggx(ndotv, roughness, SAMPLE_COUNT);
            let r = (scale.clamp(0.0, 1.0) * 255.0).round() as u8;
            let g = (bias.clamp(0.0, 1.0) * 255.0).round() as u8;
            bytes.extend_from_slice(&[r, g, 0, 255]);
        }
    }
    bytes
}

fn radical_inverse_vdc(mut bits: u32) -> f32 {
    bits = bits.rotate_right(16);
    bits = ((bits & 0x5555_5555) << 1) | ((bits & 0xAAAA_AAAA) >> 1);
    bits = ((bits & 0x3333_3333) << 2) | ((bits & 0xCCCC_CCCC) >> 2);
    bits = ((bits & 0x0F0F_0F0F) << 4) | ((bits & 0xF0F0_F0F0) >> 4);
    bits = ((bits & 0x00FF_00FF) << 8) | ((bits & 0xFF00_FF00) >> 8);
    (bits as f32) * 2.328_306_4e-10
}

fn integrate_brdf_ggx(ndotv: f32, roughness: f32, sample_count: u32) -> (f32, f32) {
    let vx = (1.0 - ndotv * ndotv).max(0.0).sqrt();
    let vz = ndotv;
    let a = roughness * roughness;
    let a2 = a * a;
    let k = a / 2.0;

    let mut scale = 0.0f32;
    let mut bias = 0.0f32;

    for i in 0..sample_count {
        let xi1 = (i as f32) / (sample_count as f32);
        let xi2 = radical_inverse_vdc(i);

        let phi = 2.0 * PI * xi1;
        let cos_theta = ((1.0 - xi2) / (1.0 + (a2 - 1.0) * xi2)).max(0.0).sqrt();
        let sin_theta = (1.0 - cos_theta * cos_theta).max(0.0).sqrt();

        let hx = phi.cos() * sin_theta;
        let hy = phi.sin() * sin_theta;
        let hz = cos_theta;

        let vdoth = (vx * hx + vz * hz).max(0.0);
        let lx = 2.0 * vdoth * hx - vx;
        let ly = 2.0 * vdoth * hy;
        let lz = 2.0 * vdoth * hz - vz;
        let _ = (lx, ly);

        let ndotl = lz.max(0.0);
        let ndoth = hz.max(0.0);

        if ndotl > 0.0 {
            let gv = ndotv / (ndotv * (1.0 - k) + k).max(1e-5);
            let gl = ndotl / (ndotl * (1.0 - k) + k).max(1e-5);
            let g_vis = (gv * gl * vdoth) / (ndoth * ndotv).max(1e-5);
            let fc = (1.0 - vdoth).powi(5);
            scale += (1.0 - fc) * g_vis;
            bias += fc * g_vis;
        }
    }

    let inv = 1.0 / (sample_count as f32);
    (scale * inv, bias * inv)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_uncompressed_radiance_hdr_and_builds_prefiltered_mips() {
        let mut buf = Vec::new();
        buf.extend_from_slice(b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 2 +X 4\n");
        for _ in 0..(2 * 4) {
            // RGBE for ~(1.0, 0.5, 0.25): exponent 129 => scale = 2^(129-136) = 1/128
            buf.extend_from_slice(&[128, 64, 32, 129]);
        }
        let img = parse_radiance_hdr(&buf).expect("valid uncompressed HDR");
        assert_eq!(img.width, 4);
        assert_eq!(img.height, 2);
        assert!((img.pixels[0][0] - 1.0).abs() < 0.02);
        assert!((img.pixels[0][1] - 0.5).abs() < 0.02);

        let mips = build_prefiltered_mips(&img, 16, 8, 4);
        assert_eq!(mips.len(), 4);
        assert_eq!((mips[0].0, mips[0].1), (16, 8));
        assert_eq!((mips[3].0, mips[3].1), (2, 1));
    }

    #[test]
    fn generates_physically_valid_ggx_brdf_lut() {
        let lut = generate_ggx_brdf_lut_rgba8(16);
        assert_eq!(lut.len(), 16 * 16 * 4);
        // Smooth head-on pixel (high ndotv, low roughness) should have scale close to 1.0 and bias near 0.0
        let idx = (15 * 4) as usize;
        assert!(lut[idx] > 210, "expected high scale, got {}", lut[idx]);
        assert!(lut[idx + 1] < 35, "expected low bias, got {}", lut[idx + 1]);
    }

    #[test]
    fn rejects_unsupported_hdr_orientation_and_handles_empty_hdr_mips() {
        let bad = b"#?RADIANCE\n\n+X 2 -Y 2\n0000000000000000";
        assert!(parse_radiance_hdr(bad).is_err());

        let empty = HdrImage {
            width: 0,
            height: 0,
            pixels: Vec::new(),
        };
        let mips = build_prefiltered_mips(&empty, 8, 4, 3);
        assert_eq!(mips.len(), 3);
        assert_eq!(mips[0].2.len(), 8 * 4 * 4);
    }

    #[test]
    fn rejects_truncated_and_over_budget_hdr_headers_before_allocating() {
        // 51-byte truncated 2048x1024 header must fail before allocating ~24 MiB pixel buffer.
        let truncated_2k = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1024 +X 2048\n";
        let err = parse_radiance_hdr(truncated_2k).unwrap_err();
        assert!(
            err.to_string().contains("truncated HDR pixel payload"),
            "unexpected error: {err}"
        );

        // 8192x4096 header (384 MiB RGB f32) exceeds default 64 MiB decoded budget.
        let over_budget_8k = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 4096 +X 8192\n";
        let err_8k = parse_radiance_hdr(over_budget_8k).unwrap_err();
        assert!(
            err_8k.to_string().contains("exceeds configured budget"),
            "unexpected 8K error: {err_8k}"
        );

        // Valid RLE-compressed 16x4 HDR succeeds within budget and fails if budget is tightened.
        let mut rle_hdr = Vec::new();
        rle_hdr.extend_from_slice(b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 4 +X 16\n");
        for _ in 0..4 {
            rle_hdr.extend_from_slice(&[2, 2, 0, 16]); // new-RLE header for width=16
                                                       // 4 channels, each a 16-pixel run (128 + 16 = 144)
            rle_hdr.extend_from_slice(&[144, 128]); // R
            rle_hdr.extend_from_slice(&[144, 64]); // G
            rle_hdr.extend_from_slice(&[144, 32]); // B
            rle_hdr.extend_from_slice(&[144, 129]); // E
        }
        let img = parse_radiance_hdr_with_budget(&rle_hdr, 16 * 4 * 12).expect("exact budget");
        assert_eq!((img.width, img.height), (16, 4));
        assert!((img.pixels[0][0] - 1.0).abs() < 0.02);

        // Truncating final byte fails during scanline dry-run validation.
        let truncated_tail = &rle_hdr[..rle_hdr.len() - 1];
        assert!(parse_radiance_hdr(truncated_tail).is_err());

        // Budget smaller than decoded RGB f32 bytes rejects before decoding.
        assert!(parse_radiance_hdr_with_budget(&rle_hdr, 16 * 4 * 12 - 1).is_err());
    }
}
