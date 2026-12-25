// OgreWM Multi-Stage Dual Kawase Bloom Shader (WGSL)
// Prefilter + Downsample + Tent Upsample pyramid operating on half/quarter-res HDR targets.

struct BloomUniform {
    // x = 1/src_w, y = 1/src_h, z = threshold, w = radius_scale
    params: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u_bloom: BloomUniform;
@group(0) @binding(1) var t_src: texture_2d<f32>;
@group(0) @binding(2) var s_src: sampler;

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
    let p = pos[idx];
    var out: VsOut;
    out.clip_pos = vec4<f32>(p, 0.0, 1.0);
    out.uv = vec2<f32>(p.x * 0.5 + 0.5, 1.0 - (p.y * 0.5 + 0.5));
    return out;
}

fn kawase_downsample(uv: vec2<f32>, texel: vec2<f32>) -> vec3<f32> {
    let c = textureSampleLevel(t_src, s_src, uv, 0.0).rgb * 4.0;
    let a = textureSampleLevel(t_src, s_src, uv + vec2<f32>(-texel.x, -texel.y), 0.0).rgb;
    let b = textureSampleLevel(t_src, s_src, uv + vec2<f32>( texel.x, -texel.y), 0.0).rgb;
    let d = textureSampleLevel(t_src, s_src, uv + vec2<f32>(-texel.x,  texel.y), 0.0).rgb;
    let e = textureSampleLevel(t_src, s_src, uv + vec2<f32>( texel.x,  texel.y), 0.0).rgb;
    return (c + a + b + d + e) * 0.125;
}

@fragment
fn fs_bloom_prefilter(in: VsOut) -> @location(0) vec4<f32> {
    let sample = kawase_downsample(in.uv, u_bloom.params.xy * u_bloom.params.w);
    let threshold = u_bloom.params.z;
    let bright = max(sample - vec3<f32>(threshold), vec3<f32>(0.0));
    return vec4<f32>(bright, 1.0);
}

@fragment
fn fs_bloom_downsample(in: VsOut) -> @location(0) vec4<f32> {
    let sample = kawase_downsample(in.uv, u_bloom.params.xy * u_bloom.params.w);
    return vec4<f32>(sample, 1.0);
}

@fragment
fn fs_bloom_upsample(in: VsOut) -> @location(0) vec4<f32> {
    let t = u_bloom.params.xy * u_bloom.params.w;
    let a = textureSampleLevel(t_src, s_src, in.uv + vec2<f32>(-t.x, -t.y), 0.0).rgb;
    let b = textureSampleLevel(t_src, s_src, in.uv + vec2<f32>( t.x, -t.y), 0.0).rgb;
    let c = textureSampleLevel(t_src, s_src, in.uv + vec2<f32>(-t.x,  t.y), 0.0).rgb;
    let d = textureSampleLevel(t_src, s_src, in.uv + vec2<f32>( t.x,  t.y), 0.0).rgb;
    let e = textureSampleLevel(t_src, s_src, in.uv + vec2<f32>(-2.0 * t.x, 0.0), 0.0).rgb;
    let f = textureSampleLevel(t_src, s_src, in.uv + vec2<f32>( 2.0 * t.x, 0.0), 0.0).rgb;
    let g = textureSampleLevel(t_src, s_src, in.uv + vec2<f32>(0.0, -2.0 * t.y), 0.0).rgb;
    let h = textureSampleLevel(t_src, s_src, in.uv + vec2<f32>(0.0,  2.0 * t.y), 0.0).rgb;
    let sum = (a + b + c + d) * 2.0 + e + f + g + h;
    return vec4<f32>(sum / 12.0, 1.0);
}
