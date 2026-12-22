// OgreWM Compositor Post-Process Shader (WGSL)
// Features: Bloom bright-pass halo, lightweight FXAA edge smoothing, and ACES Filmic Tone Mapping.

struct CompositorUniform {
    params: vec4<f32>,     // x = exposure, y = bloom_intensity, z = fxaa_enabled, w = tone_mapping_enabled
    texel_size: vec4<f32>, // x = 1/w, y = 1/h
};

@group(0) @binding(0) var<uniform> u_comp: CompositorUniform;
@group(0) @binding(1) var t_scene: texture_2d<f32>;
@group(0) @binding(2) var s_scene: sampler;

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_fullscreen(@builtin(vertex_index) idx: u32) -> VsOut {
    var pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -3.0),
        vec2<f32>(3.0, 1.0),
        vec2<f32>(-1.0, 1.0),
    );
    var out: VsOut;
    let p = pos[idx];
    out.clip_pos = vec4<f32>(p, 0.0, 1.0);
    out.uv = vec2<f32>(p.x * 0.5 + 0.5, 1.0 - (p.y * 0.5 + 0.5));
    return out;
}

fn luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.299, 0.587, 0.114));
}

fn aces_filmic(x: vec3<f32>) -> vec3<f32> {
    let a = 2.51;
    let b = 0.03;
    let c = 2.43;
    let d = 0.59;
    let e = 0.14;
    return clamp((x * (a * x + b)) / (x * (c * x + d) + e), vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fs_post(in: VsOut) -> @location(0) vec4<f32> {
    let texel = u_comp.texel_size.xy;
    let center = textureSampleLevel(t_scene, s_scene, in.uv, 0.0).rgb;

    var color = center;

    // Lightweight FXAA luma edge smoothing
    if (u_comp.params.z > 0.5) {
        let c_nw = textureSampleLevel(t_scene, s_scene, in.uv + vec2<f32>(-texel.x, -texel.y), 0.0).rgb;
        let c_ne = textureSampleLevel(t_scene, s_scene, in.uv + vec2<f32>( texel.x, -texel.y), 0.0).rgb;
        let c_sw = textureSampleLevel(t_scene, s_scene, in.uv + vec2<f32>(-texel.x,  texel.y), 0.0).rgb;
        let c_se = textureSampleLevel(t_scene, s_scene, in.uv + vec2<f32>( texel.x,  texel.y), 0.0).rgb;

        let l_m = luma(center);
        let l_nw = luma(c_nw);
        let l_ne = luma(c_ne);
        let l_sw = luma(c_sw);
        let l_se = luma(c_se);

        let l_min = min(l_m, min(min(l_nw, l_ne), min(l_sw, l_se)));
        let l_max = max(l_m, max(max(l_nw, l_ne), max(l_sw, l_se)));
        let contrast = l_max - l_min;

        if (contrast > max(0.05, l_max * 0.125)) {
            let avg = (c_nw + c_ne + c_sw + c_se) * 0.25;
            color = mix(center, avg, 0.35);
        }
    }

    // Soft bright-extract bloom glow
    let bloom_strength = u_comp.params.y;
    if (bloom_strength > 0.001) {
        let r = texel * 2.5;
        let b1 = textureSampleLevel(t_scene, s_scene, in.uv + vec2<f32>( r.x,  0.0), 0.0).rgb;
        let b2 = textureSampleLevel(t_scene, s_scene, in.uv + vec2<f32>(-r.x,  0.0), 0.0).rgb;
        let b3 = textureSampleLevel(t_scene, s_scene, in.uv + vec2<f32>( 0.0,  r.y), 0.0).rgb;
        let b4 = textureSampleLevel(t_scene, s_scene, in.uv + vec2<f32>( 0.0, -r.y), 0.0).rgb;
        let avg_bloom = (b1 + b2 + b3 + b4) * 0.25;
        let bright = max(avg_bloom - vec3<f32>(0.75), vec3<f32>(0.0));
        color = color + bright * bloom_strength;
    }

    color = max(color * u_comp.params.x, vec3<f32>(0.0));

    if (u_comp.params.w > 0.5) {
        color = aces_filmic(color);
    } else {
        color = clamp(color, vec3<f32>(0.0), vec3<f32>(1.0));
    }

    // Apply explicit sRGB gamma encoding when swapchain format is non-sRGB (e.g. WebGPU bgra8unorm)
    // so WebGPU, WebGL 2, Metal, and Vulkan produce identical perceptual brightness.
    if (u_comp.texel_size.z > 0.5) {
        color = pow(max(color, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.2));
    }

    return vec4<f32>(color, 1.0);
}
