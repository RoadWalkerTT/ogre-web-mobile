// OgreWM HDRI Skybox Pass (WGSL)
// Samples the Split-Sum prefiltered equirectangular environment texture at z = 1.0 (depth LessEqual)
// so occluded pixels incur zero shading cost and transparent geometry blends naturally over the sky.

const PI: f32 = 3.14159265359;
const IBL_HDR_SCALE: f32 = 4.0;

struct CameraUniform {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    cascade_vp: array<mat4x4<f32>, 3>,
    spot_vp: mat4x4<f32>,
    cascade_splits: vec4<f32>,
    spot_shadow_info: vec4<f32>,
    camera_pos: vec4<f32>,
    camera_forward: vec4<f32>,
    skybox_params: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u_camera: CameraUniform;
@group(0) @binding(5) var t_env_prefilter: texture_2d<f32>;
@group(0) @binding(7) var s_ibl: sampler;

struct SkyboxOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

@vertex
fn vs_skybox(@builtin(vertex_index) idx: u32) -> SkyboxOut {
    var pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -3.0),
        vec2<f32>(3.0, 1.0),
        vec2<f32>(-1.0, 1.0),
    );
    let p = pos[idx];
    var out: SkyboxOut;
    out.clip_pos = vec4<f32>(p, 1.0, 1.0);
    out.ndc = p;
    return out;
}

fn dir_to_equirect_uv(d: vec3<f32>) -> vec2<f32> {
    let len_sq = dot(d, d);
    let dir = select(vec3<f32>(0.0, 1.0, 0.0), d * inverseSqrt(max(len_sq, 1e-8)), len_sq > 1e-8);
    let phi = atan2(dir.x, dir.z);
    let theta = acos(clamp(dir.y, -1.0, 1.0));
    return vec2<f32>(phi / (2.0 * PI) + 0.5, theta / PI);
}

@fragment
fn fs_skybox(in: SkyboxOut) -> @location(0) vec4<f32> {
    let far_world = u_camera.inv_view_proj * vec4<f32>(in.ndc, 1.0, 1.0);
    let near_world = u_camera.inv_view_proj * vec4<f32>(in.ndc, 0.0, 1.0);
    let p_far = far_world.xyz / max(abs(far_world.w), 1e-5) * sign(select(1.0, far_world.w, far_world.w != 0.0));
    let p_near = near_world.xyz / max(abs(near_world.w), 1e-5) * sign(select(1.0, near_world.w, near_world.w != 0.0));
    let ray_dir = p_far - p_near;
    let uv = dir_to_equirect_uv(ray_dir);
    let mip = clamp(u_camera.skybox_params.x, 0.0, 1.0) * 4.0;
    let radiance = textureSampleLevel(t_env_prefilter, s_ibl, uv, mip).rgb * IBL_HDR_SCALE;
    return vec4<f32>(radiance, 1.0);
}
