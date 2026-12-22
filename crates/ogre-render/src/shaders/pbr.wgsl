// OgreWM Full Cook-Torrance GGX PBR Shader (WGSL)
// Features: GPU Hardware Skinning (64 joints), GPU Instancing, Multi-Light (up to 4),
// Split-Sum HDRI IBL (Prefiltered EnvMap + GGX BRDF LUT), Albedo + Normal + ORM + Emissive Textures,
// and 3x3 PCF Shadows. Total textures = 7 (strictly within WebGL 2 16-texture budget).

const PI: f32 = 3.14159265359;
const IBL_HDR_SCALE: f32 = 4.0;

struct CameraUniform {
    view_proj: mat4x4<f32>,
    light_view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
};

struct SkinUniform {
    joints: array<mat4x4<f32>, 64>,
};

struct GpuLight {
    pos_type: vec4<f32>,
    dir_range: vec4<f32>,
    color_intensity: vec4<f32>,
};

struct LightArrayUniform {
    lights: array<GpuLight, 4>,
    ambient_count: vec4<f32>,
    shadow_params: vec4<f32>, // x = shadow_on, y = bias, z = ibl_intensity, w = env_preset (0/1/2)
};

struct MaterialUniform {
    base_color: vec4<f32>,
    emissive_metallic: vec4<f32>,
    pbr_params: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u_camera: CameraUniform;
@group(0) @binding(1) var<uniform> u_lights: LightArrayUniform;
@group(0) @binding(2) var t_shadow: texture_depth_2d;
@group(0) @binding(3) var s_shadow: sampler_comparison;
@group(0) @binding(4) var<uniform> u_skin: SkinUniform;
@group(0) @binding(5) var t_env_prefilter: texture_2d<f32>;
@group(0) @binding(6) var t_brdf_lut: texture_2d<f32>;
@group(0) @binding(7) var s_ibl: sampler;

@group(1) @binding(0) var<uniform> u_material: MaterialUniform;
@group(1) @binding(1) var t_albedo: texture_2d<f32>;
@group(1) @binding(2) var t_normal: texture_2d<f32>;
@group(1) @binding(3) var t_orm: texture_2d<f32>;
@group(1) @binding(4) var t_emissive: texture_2d<f32>;
@group(1) @binding(5) var s_material: sampler;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) joints: vec4<u32>,
    @location(4) weights: vec4<f32>,
};

struct InstanceInput {
    @location(5) model_col0: vec4<f32>,
    @location(6) model_col1: vec4<f32>,
    @location(7) model_col2: vec4<f32>,
    @location(8) model_col3: vec4<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) light_clip_pos: vec4<f32>,
};

@vertex
fn vs_main(in: VertexInput, inst: InstanceInput) -> VertexOutput {
    var out: VertexOutput;
    let model = mat4x4<f32>(
        inst.model_col0,
        inst.model_col1,
        inst.model_col2,
        inst.model_col3,
    );

    var local_pos = vec4<f32>(in.position, 1.0);
    var local_normal = vec4<f32>(in.normal, 0.0);
    let w_sum = in.weights.x + in.weights.y + in.weights.z + in.weights.w;
    if (w_sum > 0.0001) {
        let w = in.weights / w_sum;
        let skin_mat = u_skin.joints[min(in.joints.x, 63u)] * w.x
            + u_skin.joints[min(in.joints.y, 63u)] * w.y
            + u_skin.joints[min(in.joints.z, 63u)] * w.z
            + u_skin.joints[min(in.joints.w, 63u)] * w.w;
        local_pos = skin_mat * local_pos;
        local_normal = skin_mat * local_normal;
    }

    let world_position = model * local_pos;
    out.world_pos = world_position.xyz;
    out.world_normal = normalize((model * local_normal).xyz);
    out.uv = in.uv;
    out.clip_position = u_camera.view_proj * world_position;
    out.light_clip_pos = u_camera.light_view_proj * world_position;
    return out;
}

fn distribution_ggx(ndoth: f32, roughness: f32) -> f32 {
    let a = roughness * roughness;
    let a2 = a * a;
    let denom = ndoth * ndoth * (a2 - 1.0) + 1.0;
    return a2 / max(PI * denom * denom, 0.0001);
}

fn geometry_schlick_ggx(ndotv: f32, roughness: f32) -> f32 {
    let r = roughness + 1.0;
    let k = (r * r) / 8.0;
    return ndotv / max(ndotv * (1.0 - k) + k, 0.0001);
}

fn geometry_smith(ndotv: f32, ndotl: f32, roughness: f32) -> f32 {
    return geometry_schlick_ggx(ndotv, roughness) * geometry_schlick_ggx(ndotl, roughness);
}

fn fresnel_schlick(cos_theta: f32, f0: vec3<f32>) -> vec3<f32> {
    return f0 + (vec3<f32>(1.0) - f0) * pow(clamp(1.0 - cos_theta, 0.0, 1.0), 5.0);
}

fn perturb_normal(n: vec3<f32>, world_pos: vec3<f32>, uv: vec2<f32>, normal_sample: vec3<f32>, scale: f32) -> vec3<f32> {
    let map_n = (normal_sample * 2.0 - vec3<f32>(1.0)) * vec3<f32>(scale, scale, 1.0);
    let dp1 = dpdx(world_pos);
    let dp2 = dpdy(world_pos);
    let duv1 = dpdx(uv);
    let duv2 = dpdy(uv);

    let dp2perp = cross(dp2, n);
    let dp1perp = cross(n, dp1);
    let t = dp2perp * duv1.x + dp1perp * duv2.x;
    let b = dp2perp * duv1.y + dp1perp * duv2.y;
    let inv_max = inverseSqrt(max(dot(t, t), dot(b, b)) + 1e-6);
    let tbn = mat3x3<f32>(t * inv_max, b * inv_max, n);
    return normalize(tbn * map_n);
}

fn sample_shadow_pcf(light_clip_pos: vec4<f32>, bias: f32) -> f32 {
    let ndc = light_clip_pos.xyz / max(light_clip_pos.w, 0.0001);
    let shadow_uv = vec2<f32>(ndc.x * 0.5 + 0.5, 1.0 - (ndc.y * 0.5 + 0.5));
    let depth = ndc.z - bias;
    let texel = 1.0 / 1024.0;

    var sum = 0.0;
    for (var y: i32 = -1; y <= 1; y = y + 1) {
        for (var x: i32 = -1; x <= 1; x = x + 1) {
            let offset = vec2<f32>(f32(x), f32(y)) * texel;
            let uv_clamped = clamp(shadow_uv + offset, vec2<f32>(0.0), vec2<f32>(1.0));
            sum = sum + textureSampleCompare(t_shadow, s_shadow, uv_clamped, clamp(depth, 0.0, 1.0));
        }
    }

    let in_bounds = shadow_uv.x >= 0.0 && shadow_uv.x <= 1.0 && shadow_uv.y >= 0.0 && shadow_uv.y <= 1.0 && ndc.z >= 0.0 && ndc.z <= 1.0;
    return select(1.0, sum / 9.0, in_bounds);
}

fn fresnel_schlick_roughness(cos_theta: f32, f0: vec3<f32>, roughness: f32) -> vec3<f32> {
    return f0 + (max(vec3<f32>(1.0 - roughness), f0) - f0) * pow(clamp(1.0 - cos_theta, 0.0, 1.0), 5.0);
}

fn dir_to_equirect_uv(d: vec3<f32>) -> vec2<f32> {
    let dir = normalize(d);
    let phi = atan2(dir.x, dir.z);
    let theta = acos(clamp(dir.y, -1.0, 1.0));
    return vec2<f32>(phi / (2.0 * PI) + 0.5, theta / PI);
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let tex_albedo = textureSample(t_albedo, s_material, in.uv);
    let tex_normal = textureSample(t_normal, s_material, in.uv).xyz;
    let tex_orm = textureSample(t_orm, s_material, in.uv).rgb;
    let tex_emissive = textureSample(t_emissive, s_material, in.uv).rgb;

    let base_rgba = u_material.base_color * tex_albedo;
    let alpha_cutoff = u_material.pbr_params.w;
    if (alpha_cutoff >= 0.0 && base_rgba.a < alpha_cutoff) {
        discard;
    }

    let albedo = base_rgba.rgb;
    // Packed ORM convention: R = Occlusion, G = Roughness, B = Metallic
    let metallic = clamp(u_material.emissive_metallic.w * tex_orm.b, 0.0, 1.0);
    let roughness = clamp(u_material.pbr_params.x * tex_orm.g, 0.04, 1.0);
    let normal_scale = u_material.pbr_params.y;
    let ao = mix(1.0, tex_orm.r, clamp(u_material.pbr_params.z, 0.0, 1.0));

    let geom_n = normalize(in.world_normal);
    let n = perturb_normal(geom_n, in.world_pos, in.uv, tex_normal, normal_scale);
    let v = normalize(u_camera.camera_pos.xyz - in.world_pos);
    let ndotv = max(dot(n, v), 0.001);

    let f0 = mix(vec3<f32>(0.04), albedo, metallic);
    let shadow_factor = select(1.0, sample_shadow_pcf(in.light_clip_pos, u_lights.shadow_params.y), u_lights.shadow_params.x > 0.5);

    var lo = vec3<f32>(0.0);
    let light_count = u32(clamp(u_lights.ambient_count.w, 0.0, 4.0));

    for (var i: u32 = 0u; i < 4u; i = i + 1u) {
        if (i >= light_count) {
            break;
        }
        let light = u_lights.lights[i];
        let is_directional = light.pos_type.w < 0.5;
        var l = normalize(-light.dir_range.xyz);
        var attenuation = 1.0;

        if (!is_directional) {
            let to_light = light.pos_type.xyz - in.world_pos;
            let dist = max(length(to_light), 0.001);
            l = to_light / dist;
            let range = max(light.dir_range.w, 0.1);
            let norm_d = clamp(1.0 - (dist / range), 0.0, 1.0);
            attenuation = (norm_d * norm_d) / (1.0 + 0.15 * dist * dist);
        }

        let h = normalize(v + l);
        let ndotl = max(dot(n, l), 0.0);
        let ndoth = max(dot(n, h), 0.0);
        let hdotv = max(dot(h, v), 0.0);

        let d = distribution_ggx(ndoth, roughness);
        let g = geometry_smith(ndotv, ndotl, roughness);
        let f = fresnel_schlick(hdotv, f0);

        let spec = (d * g * f) / max(4.0 * ndotv * ndotl, 0.001);
        let kd = (vec3<f32>(1.0) - f) * (1.0 - metallic);
        let diffuse = kd * albedo / PI;

        let radiance = light.color_intensity.rgb * light.color_intensity.w * attenuation;
        let vis = select(1.0, shadow_factor, i == 0u && is_directional);
        lo = lo + (diffuse + spec) * radiance * ndotl * vis;
    }

    let reflect_dir = reflect(-v, n);
    let f_ibl = fresnel_schlick_roughness(ndotv, f0, roughness);
    let kd_ibl = (vec3<f32>(1.0) - f_ibl) * (1.0 - metallic);
    let prefiltered = textureSampleLevel(t_env_prefilter, s_ibl, dir_to_equirect_uv(reflect_dir), roughness * 4.0).rgb * IBL_HDR_SCALE;
    let irradiance = textureSampleLevel(t_env_prefilter, s_ibl, dir_to_equirect_uv(n), 4.0).rgb * IBL_HDR_SCALE;
    let brdf = textureSampleLevel(t_brdf_lut, s_ibl, vec2<f32>(ndotv, roughness), 0.0).rg;
    let env_spec = prefiltered * (f_ibl * brdf.x + brdf.y);
    let env_diff = irradiance * albedo * kd_ibl * 0.65;
    let ibl = (env_diff + env_spec) * u_lights.shadow_params.z * ao;

    let ambient = albedo * u_lights.ambient_count.rgb * ao;
    let emissive = u_material.emissive_metallic.rgb * tex_emissive;
    let color = ambient + ibl + lo + emissive;

    return vec4<f32>(color, base_rgba.a);
}
