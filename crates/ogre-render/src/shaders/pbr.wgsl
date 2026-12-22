// OgreWM Full Cook-Torrance GGX PBR Shader (WGSL) - v0.4.0
// Features: GPU Hardware Skinning (64 joints), GPU Instancing, Inverse-Transpose Normal Matrix,
// 3-Cascade CSM 3x3 PCF Shadows, Multi-Light (Directional/Point/Spot Cone), PBR Clearcoat,
// Double-Sided Normal Flip, Split-Sum HDRI IBL (Prefiltered EnvMap + GGX BRDF LUT),
// and Albedo + Normal + ORM + Emissive Textures (7 total textures, WebGL 2 compliant).

const PI: f32 = 3.14159265359;
const IBL_HDR_SCALE: f32 = 4.0;
const SHADOW_TILE_SIZE: f32 = 512.0;

struct CameraUniform {
    view_proj: mat4x4<f32>,
    cascade_vp: array<mat4x4<f32>, 3>,
    cascade_splits: vec4<f32>,
    camera_pos: vec4<f32>,
    camera_forward: vec4<f32>,
};

struct SkinUniform {
    joints: array<mat4x4<f32>, 64>,
};

struct GpuLight {
    pos_type: vec4<f32>,
    dir_range: vec4<f32>,
    color_intensity: vec4<f32>,
    spot_params: vec4<f32>,
};

struct LightArrayUniform {
    lights: array<GpuLight, 4>,
    ambient_count: vec4<f32>,
    shadow_params: vec4<f32>,
};

struct MaterialUniform {
    base_color: vec4<f32>,
    emissive_metallic: vec4<f32>,
    pbr_params: vec4<f32>,
    clearcoat_params: vec4<f32>,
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
};

/// Cofactor (adjugate-transpose) of upper-left 3x3 for exact normals under non-uniform scaling.
fn cofactor_mat3(m: mat3x3<f32>) -> mat3x3<f32> {
    let c0 = cross(m[1], m[2]);
    let c1 = cross(m[2], m[0]);
    let c2 = cross(m[0], m[1]);
    return mat3x3<f32>(c0, c1, c2);
}

fn safe_normalize(v: vec3<f32>, fallback: vec3<f32>) -> vec3<f32> {
    let len_sq = dot(v, v);
    return select(fallback, v * inverseSqrt(len_sq), len_sq > 1e-8);
}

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
    var local_normal = in.normal;
    let w_sum = in.weights.x + in.weights.y + in.weights.z + in.weights.w;
    if (w_sum > 0.0001) {
        let w = in.weights / w_sum;
        let skin_mat = u_skin.joints[min(in.joints.x, 63u)] * w.x
            + u_skin.joints[min(in.joints.y, 63u)] * w.y
            + u_skin.joints[min(in.joints.z, 63u)] * w.z
            + u_skin.joints[min(in.joints.w, 63u)] * w.w;
        local_pos = skin_mat * local_pos;
        let skin_m3 = mat3x3<f32>(skin_mat[0].xyz, skin_mat[1].xyz, skin_mat[2].xyz);
        local_normal = safe_normalize(cofactor_mat3(skin_m3) * local_normal, vec3<f32>(0.0, 1.0, 0.0));
    }

    let model_m3 = mat3x3<f32>(model[0].xyz, model[1].xyz, model[2].xyz);
    let normal_mat = cofactor_mat3(model_m3);

    let world_position = model * local_pos;
    out.world_pos = world_position.xyz;
    out.world_normal = safe_normalize(normal_mat * local_normal, vec3<f32>(0.0, 1.0, 0.0));
    out.uv = in.uv;
    out.clip_position = u_camera.view_proj * world_position;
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

fn fresnel_schlick_roughness(cos_theta: f32, f0: vec3<f32>, roughness: f32) -> vec3<f32> {
    return f0 + (max(vec3<f32>(1.0 - roughness), f0) - f0) * pow(clamp(1.0 - cos_theta, 0.0, 1.0), 5.0);
}

fn dir_to_equirect_uv(d: vec3<f32>) -> vec2<f32> {
    let dir = safe_normalize(d, vec3<f32>(0.0, 1.0, 0.0));
    let phi = atan2(dir.x, dir.z);
    let theta = acos(clamp(dir.y, -1.0, 1.0));
    return vec2<f32>(phi / (2.0 * PI) + 0.5, theta / PI);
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
    return safe_normalize(tbn * map_n, n);
}

fn sample_cascade_tile(world_pos: vec3<f32>, cascade_idx: u32, bias: f32) -> f32 {
    let light_clip = u_camera.cascade_vp[cascade_idx] * vec4<f32>(world_pos, 1.0);
    let ndc = light_clip.xyz / max(light_clip.w, 0.0001);
    let tile_uv = vec2<f32>(ndc.x * 0.5 + 0.5, 1.0 - (ndc.y * 0.5 + 0.5));
    let depth = ndc.z - bias * (1.0 + f32(cascade_idx) * 0.5);

    let atlas_w = SHADOW_TILE_SIZE * 3.0;
    let texel = vec2<f32>(1.0 / atlas_w, 1.0 / SHADOW_TILE_SIZE);
    let tile_u_min = f32(cascade_idx) / 3.0;
    let tile_u_max = f32(cascade_idx + 1u) / 3.0;
    let base_atlas_uv = vec2<f32>(tile_u_min + tile_uv.x / 3.0, tile_uv.y);

    var sum = 0.0;
    for (var y: i32 = -1; y <= 1; y = y + 1) {
        for (var x: i32 = -1; x <= 1; x = x + 1) {
            let offset = vec2<f32>(f32(x), f32(y)) * texel;
            let uv_clamped = vec2<f32>(
                clamp(base_atlas_uv.x + offset.x, tile_u_min + texel.x, tile_u_max - texel.x),
                clamp(base_atlas_uv.y + offset.y, texel.y, 1.0 - texel.y),
            );
            sum = sum + textureSampleCompareLevel(t_shadow, s_shadow, uv_clamped, clamp(depth, 0.0, 1.0));
        }
    }

    let in_bounds = tile_uv.x >= 0.0 && tile_uv.x <= 1.0 && tile_uv.y >= 0.0 && tile_uv.y <= 1.0 && ndc.z >= 0.0 && ndc.z <= 1.0;
    return select(1.0, sum / 9.0, in_bounds);
}

fn sample_csm_shadow_pcf(world_pos: vec3<f32>, bias: f32) -> f32 {
    let view_depth = max(dot(world_pos - u_camera.camera_pos.xyz, u_camera.camera_forward.xyz), 0.0);
    let s0 = u_camera.cascade_splits.x;
    let s1 = u_camera.cascade_splits.y;

    if (view_depth <= s0) {
        let primary = sample_cascade_tile(world_pos, 0u, bias);
        let blend_start = s0 * 0.85;
        if (view_depth > blend_start) {
            let t = clamp((view_depth - blend_start) / max(s0 - blend_start, 0.001), 0.0, 1.0);
            let next = sample_cascade_tile(world_pos, 1u, bias);
            return mix(primary, next, t);
        }
        return primary;
    } else if (view_depth <= s1) {
        let primary = sample_cascade_tile(world_pos, 1u, bias);
        let blend_start = s1 * 0.85;
        if (view_depth > blend_start) {
            let t = clamp((view_depth - blend_start) / max(s1 - blend_start, 0.001), 0.0, 1.0);
            let next = sample_cascade_tile(world_pos, 2u, bias);
            return mix(primary, next, t);
        }
        return primary;
    }
    return sample_cascade_tile(world_pos, 2u, bias);
}

@fragment
fn fs_main(in: VertexOutput, @builtin(front_facing) is_front: bool) -> @location(0) vec4<f32> {
    let tex_albedo = textureSample(t_albedo, s_material, in.uv);
    let tex_normal = textureSample(t_normal, s_material, in.uv).xyz;
    let tex_orm = textureSample(t_orm, s_material, in.uv).rgb;
    let tex_emissive = textureSample(t_emissive, s_material, in.uv).rgb;

    // Compute screen-space normal derivatives BEFORE alpha-mask discard to uphold WGSL uniformity.
    let normal_scale = u_material.pbr_params.y;
    let raw_n = safe_normalize(in.world_normal, vec3<f32>(0.0, 1.0, 0.0));
    let geom_n = select(-raw_n, raw_n, is_front);
    let n = perturb_normal(geom_n, in.world_pos, in.uv, tex_normal, normal_scale);

    let base_rgba = u_material.base_color * tex_albedo;
    let alpha_cutoff = u_material.pbr_params.w;
    if (alpha_cutoff >= 0.0 && base_rgba.a < alpha_cutoff) {
        discard;
    }

    let albedo = base_rgba.rgb;
    let metallic = clamp(u_material.emissive_metallic.w * tex_orm.b, 0.0, 1.0);
    let roughness = clamp(u_material.pbr_params.x * tex_orm.g, 0.04, 1.0);
    let ao = mix(1.0, tex_orm.r, clamp(u_material.pbr_params.z, 0.0, 1.0));
    let clearcoat = clamp(u_material.clearcoat_params.x, 0.0, 1.0);
    let clearcoat_roughness = clamp(u_material.clearcoat_params.y, 0.04, 1.0);

    let v = safe_normalize(u_camera.camera_pos.xyz - in.world_pos, vec3<f32>(0.0, 0.0, 1.0));
    let ndotv = max(dot(n, v), 0.001);

    let f0 = mix(vec3<f32>(0.04), albedo, metallic);
    var shadow_factor = 1.0;
    if (u_lights.shadow_params.x > 0.5) {
        shadow_factor = sample_csm_shadow_pcf(in.world_pos, u_lights.shadow_params.y);
    }

    var lo = vec3<f32>(0.0);
    let light_count = u32(clamp(u_lights.ambient_count.w, 0.0, 4.0));

    for (var i: u32 = 0u; i < 4u; i = i + 1u) {
        if (i >= light_count) {
            break;
        }
        let light = u_lights.lights[i];
        let is_directional = light.pos_type.w < 0.5;
        let is_spot = light.pos_type.w > 1.5;
        var l = safe_normalize(-light.dir_range.xyz, vec3<f32>(0.0, 1.0, 0.0));
        var attenuation = 1.0;

        if (!is_directional) {
            let to_light = light.pos_type.xyz - in.world_pos;
            let dist = max(length(to_light), 0.001);
            l = to_light / dist;
            let range = max(light.dir_range.w, 0.1);
            let norm_d = clamp(1.0 - (dist / range), 0.0, 1.0);
            attenuation = (norm_d * norm_d) / (1.0 + 0.15 * dist * dist);

            if (is_spot) {
                let spot_dir = safe_normalize(light.dir_range.xyz, vec3<f32>(0.0, -1.0, 0.0));
                let cos_theta = dot(-l, spot_dir);
                let cone = smoothstep(light.spot_params.y, light.spot_params.x, cos_theta);
                attenuation = attenuation * cone;
            }
        }

        let h = safe_normalize(v + l, n);
        let ndotl = max(dot(n, l), 0.0);
        let ndoth = max(dot(n, h), 0.0);
        let hdotv = max(dot(h, v), 0.0);

        let d = distribution_ggx(ndoth, roughness);
        let g = geometry_smith(ndotv, ndotl, roughness);
        let f = fresnel_schlick(hdotv, f0);

        let spec = (d * g * f) / max(4.0 * ndotv * ndotl, 0.001);
        let kd = (vec3<f32>(1.0) - f) * (1.0 - metallic);
        let diffuse = kd * albedo / PI;

        // Secondary isotropic GGX Clearcoat lobe (F0 = 0.04)
        var coat_brdf = vec3<f32>(0.0);
        var base_attenuation = vec3<f32>(1.0);
        if (clearcoat > 0.001) {
            let dc = distribution_ggx(ndoth, clearcoat_roughness);
            let gc = geometry_smith(ndotv, ndotl, clearcoat_roughness);
            let fc = fresnel_schlick(hdotv, vec3<f32>(0.04)) * clearcoat;
            coat_brdf = (dc * gc * fc) / max(4.0 * ndotv * ndotl, 0.001);
            base_attenuation = vec3<f32>(1.0) - fc;
        }

        let radiance = light.color_intensity.rgb * light.color_intensity.w * attenuation;
        let vis = select(1.0, shadow_factor, i == 0u && is_directional);
        lo = lo + ((diffuse + spec) * base_attenuation + coat_brdf) * radiance * ndotl * vis;
    }

    let reflect_dir = reflect(-v, n);
    let f_ibl = fresnel_schlick_roughness(ndotv, f0, roughness);
    let kd_ibl = (vec3<f32>(1.0) - f_ibl) * (1.0 - metallic);
    let prefiltered = textureSampleLevel(t_env_prefilter, s_ibl, dir_to_equirect_uv(reflect_dir), roughness * 4.0).rgb * IBL_HDR_SCALE;
    let irradiance = textureSampleLevel(t_env_prefilter, s_ibl, dir_to_equirect_uv(n), 4.0).rgb * IBL_HDR_SCALE;
    let brdf = textureSampleLevel(t_brdf_lut, s_ibl, vec2<f32>(ndotv, roughness), 0.0).rg;
    var ibl_spec = prefiltered * (f_ibl * brdf.x + brdf.y);
    var ibl_coat_atten = vec3<f32>(1.0);
    if (clearcoat > 0.001) {
        let coat_prefiltered = textureSampleLevel(t_env_prefilter, s_ibl, dir_to_equirect_uv(reflect_dir), clearcoat_roughness * 4.0).rgb * IBL_HDR_SCALE;
        let coat_f = fresnel_schlick_roughness(ndotv, vec3<f32>(0.04), clearcoat_roughness) * clearcoat;
        ibl_coat_atten = vec3<f32>(1.0) - coat_f;
        ibl_spec = ibl_spec * ibl_coat_atten + coat_prefiltered * coat_f;
    }
    let env_diff = irradiance * albedo * kd_ibl * ibl_coat_atten * 0.65;
    let ibl = (env_diff + ibl_spec) * u_lights.shadow_params.z * ao;

    let ambient = albedo * u_lights.ambient_count.rgb * ao;
    let emissive = u_material.emissive_metallic.rgb * tex_emissive;
    let color = ambient + ibl + lo + emissive;

    return vec4<f32>(color, base_rgba.a);
}
