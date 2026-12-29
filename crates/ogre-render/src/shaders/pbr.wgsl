// OgreWM Full Cook-Torrance GGX PBR Shader (WGSL) - v0.4.0
// Features: GPU Hardware Skinning (64 joints), GPU Instancing, Inverse-Transpose Normal Matrix,
// 3-Cascade CSM 3x3 PCF Shadows, Multi-Light (Directional/Point/Spot Cone), PBR Clearcoat,
// Double-Sided Normal Flip, Split-Sum HDRI IBL (Prefiltered EnvMap + GGX BRDF LUT),
// and Albedo + Normal + ORM + Emissive Textures (7 total textures, WebGL 2 compliant).

// Zero keeps all light types. Only the WebGPU three-directional pipeline
// overrides this value. Directions, intensities and shadow inputs stay live.
const FIXED_SUNS: u32 = 0u;
// Only a WebGPU draw list with no active clearcoat may skip its second lobe.
const COATED: bool = true;
// The sentinel is outside the 8-bit material mask. Dynamic maps are the default.
const FIXED_MAPS: u32 = 256u;
const PI: f32 = 3.14159265359;
const IBL_HDR_SCALE: f32 = 4.0;
const SHADOW_TILE_SIZE: f32 = 512.0;
const SHADOW_ATLAS_TILES: f32 = 4.0;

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
    regions: array<vec4<f32>, 4>,
    layers: array<vec4<f32>, 5>,
    uv_transforms: array<vec4<f32>, 4>,
    uv_rotations: vec4<f32>,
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
    @location(10) delta_a: vec4<u32>,
    @location(11) delta_b: vec4<u32>,
    @location(15) delta_c: vec4<u32>,
    @location(9) color_tangent: vec4<f32>,
};

struct InstanceInput {
    @location(5) model_col0: vec4<f32>,
    @location(6) model_col1: vec4<f32>,
    @location(7) model_col2: vec4<f32>,
    @location(8) model_col3: vec4<f32>,
    @location(12) blend_a: vec4<f32>,
    @location(13) blend_b: vec4<f32>,
    @location(14) blend_c: vec4<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) color: vec3<f32>,
    @location(4) world_tangent: vec4<f32>,
};

/// Cofactor (adjugate-transpose) of upper-left 3x3 for exact normals under non-uniform scaling.
fn cofactor_mat3(m: mat3x3<f32>) -> mat3x3<f32> {
    // Cofactors scale quadratically. Normalize the basis scale first so a
    // centimetre model does not trip safe_normalize's zero-vector fallback.
    let basis_sq = max(dot(m[0], m[0]), max(dot(m[1], m[1]), dot(m[2], m[2])));
    let c0 = cross(m[1], m[2]);
    let c1 = cross(m[2], m[0]);
    let c2 = cross(m[0], m[1]);
    return mat3x3<f32>(c0, c1, c2) * (1.0 / max(basis_sq, 1e-20));
}

fn safe_normalize(v: vec3<f32>, fallback: vec3<f32>) -> vec3<f32> {
    let len_sq = dot(v, v);
    return select(fallback, v * inverseSqrt(max(len_sq, 1e-8)), len_sq > 1e-8);
}

// Each sparse delta names its own weight. Zero in the high byte marks an empty slot.
fn shape_weight(slot: u32, inst: InstanceInput) -> f32 {
    let index = (slot - 1u) & 3u;
    if (slot <= 4u) { return inst.blend_a[index]; }
    if (slot <= 8u) { return inst.blend_b[index]; }
    return inst.blend_c[index];
}

// In shared crowd jobs, most shape slots displace position alone. A zero
// low word describes exactly zero normal displacement on all three axes.
const SKIP_EMPTY_NORMAL: bool = false;

fn shape_normal(packed: u32) -> vec3<f32> {
    let components = bitcast<vec3<i32>>(vec3<u32>(packed << 24u, packed << 16u, packed << 8u));
    return vec3<f32>(components >> vec3<u32>(24u)) * (1.0 / 256.0);
}

// Avoid fetching unused joint matrices for rigid and two-joint regions.
fn skin_matrix(joints: vec4<u32>, w: vec4<f32>) -> mat4x4<f32> {
    if (w.y == 1.0 && w.x == 0.0 && w.z == 0.0 && w.w == 0.0) {
        return u_skin.joints[min(joints.y, 63u)];
    }
    if (w.x == 1.0 && w.y == 0.0 && w.z == 0.0 && w.w == 0.0) {
        return u_skin.joints[min(joints.x, 63u)];
    }
    var mat = u_skin.joints[min(joints.x, 63u)] * w.x + u_skin.joints[min(joints.y, 63u)] * w.y;
    if (w.z != 0.0) { mat += u_skin.joints[min(joints.z, 63u)] * w.z; }
    if (w.w != 0.0) { mat += u_skin.joints[min(joints.w, 63u)] * w.w; }
    return mat;
}

fn decode_packed_tangent(packed: f32) -> vec4<f32> {
    let bits = bitcast<u32>(packed);
    if (bits == 0u) {
        return vec4<f32>(0.0);
    }
    let qx = f32(bits & 8191u) * (2.0 / 8191.0) - 1.0;
    let qy = f32((bits >> 13u) & 8191u) * (2.0 / 8191.0) - 1.0;
    let handedness = select(-1.0, 1.0, ((bits >> 26u) & 1u) != 0u);
    let z = 1.0 - abs(qx) - abs(qy);
    var t = vec3<f32>(qx, qy, z);
    if (z < 0.0) {
        t.x = (1.0 - abs(qy)) * select(-1.0, 1.0, qx >= 0.0);
        t.y = (1.0 - abs(qx)) * select(-1.0, 1.0, qy >= 0.0);
    }
    return vec4<f32>(safe_normalize(t, vec3<f32>(1.0, 0.0, 0.0)), handedness);
}

struct LocalPose {
    position: vec4<f32>,
    normal: vec3<f32>,
    tangent: vec4<f32>,
};

// Shared with the optional WebGPU pose preparation pass. A position-only
// caller does not consume the normal, so its computation can be eliminated.
fn pose_vertex(in: VertexInput, inst: InstanceInput) -> LocalPose {
    var local_pos = vec4<f32>(in.position, 1.0);
    var local_normal = in.normal;
    var local_tangent = decode_packed_tangent(in.color_tangent.w);
    if (in.delta_a.w != 0u) {
        let weight = shape_weight(in.delta_a.w >> 24u, inst);
        local_pos += vec4<f32>(bitcast<vec3<f32>>(in.delta_a.xyz) * weight, 0.0);
        if (!SKIP_EMPTY_NORMAL || (in.delta_a.w & 0xffffffu) != 0u) {
            local_normal += shape_normal(in.delta_a.w) * weight;
        }
    }
    if (in.delta_b.w != 0u) {
        let weight = shape_weight(in.delta_b.w >> 24u, inst);
        local_pos += vec4<f32>(bitcast<vec3<f32>>(in.delta_b.xyz) * weight, 0.0);
        if (!SKIP_EMPTY_NORMAL || (in.delta_b.w & 0xffffffu) != 0u) {
            local_normal += shape_normal(in.delta_b.w) * weight;
        }
    }
    if (in.delta_c.w != 0u) {
        let weight = shape_weight(in.delta_c.w >> 24u, inst);
        local_pos += vec4<f32>(bitcast<vec3<f32>>(in.delta_c.xyz) * weight, 0.0);
        if (!SKIP_EMPTY_NORMAL || (in.delta_c.w & 0xffffffu) != 0u) {
            local_normal += shape_normal(in.delta_c.w) * weight;
        }
    }
    let w_sum = in.weights.x + in.weights.y + in.weights.z + in.weights.w;
    if (w_sum > 0.0001) {
        let w = in.weights / w_sum;
        let skin_mat = skin_matrix(in.joints, w);
        local_pos = skin_mat * local_pos;
        let skin_m3 = mat3x3<f32>(skin_mat[0].xyz, skin_mat[1].xyz, skin_mat[2].xyz);
        local_normal = safe_normalize(cofactor_mat3(skin_m3) * local_normal, vec3<f32>(0.0, 1.0, 0.0));
        if (abs(local_tangent.w) > 0.5) {
            local_tangent = vec4<f32>(safe_normalize(skin_m3 * local_tangent.xyz, local_tangent.xyz), local_tangent.w);
        }
    }

    return LocalPose(local_pos, local_normal, local_tangent);
}

fn project_pose(pose: LocalPose, uv: vec2<f32>, color: vec3<f32>, inst: InstanceInput) -> VertexOutput {
    var out: VertexOutput;
    let model = mat4x4<f32>(inst.model_col0, inst.model_col1, inst.model_col2, inst.model_col3);
    let model_m3 = mat3x3<f32>(model[0].xyz, model[1].xyz, model[2].xyz);
    let normal_mat = cofactor_mat3(model_m3);

    let world_position = model * pose.position;
    out.world_pos = world_position.xyz;
    out.world_normal = safe_normalize(normal_mat * pose.normal, vec3<f32>(0.0, 1.0, 0.0));
    if (abs(pose.tangent.w) > 0.5) {
        out.world_tangent = vec4<f32>(
            safe_normalize(model_m3 * pose.tangent.xyz, vec3<f32>(1.0, 0.0, 0.0)),
            pose.tangent.w,
        );
    } else {
        out.world_tangent = vec4<f32>(0.0);
    }
    out.uv = uv;
    out.color = color;
    out.clip_position = u_camera.view_proj * world_position;
    return out;
}

@vertex
fn vs_main(in: VertexInput, inst: InstanceInput) -> VertexOutput {
    return project_pose(pose_vertex(in, inst), in.uv, in.color_tangent.xyz, inst);
}

// A reflected copy uses the same deformation, but its model and cofactor
// matrices (including the orientation change) are still evaluated per draw.
@vertex
fn vs_prepared_pose(@location(0) position: vec4<f32>, @location(1) normal: vec3<f32>,
                    @location(2) uv: vec2<f32>, @location(9) color: vec3<f32>,
                    inst: InstanceInput) -> VertexOutput {
    return project_pose(LocalPose(position, normal, vec4<f32>(0.0)), uv, color, inst);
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

fn perturb_normal_from_derivs(
    n: vec3<f32>,
    dp1: vec3<f32>,
    dp2: vec3<f32>,
    duv1: vec2<f32>,
    duv2: vec2<f32>,
    normal_sample: vec3<f32>,
    scale: f32,
) -> vec3<f32> {
    let map_n = (normal_sample * 2.0 - vec3<f32>(1.0)) * vec3<f32>(scale, scale, 1.0);
    let dp2perp = cross(dp2, n);
    let dp1perp = cross(n, dp1);
    let t = dp2perp * duv1.x + dp1perp * duv2.x;
    let b = dp2perp * duv1.y + dp1perp * duv2.y;
    let inv_max = inverseSqrt(max(dot(t, t), dot(b, b)) + 1e-6);
    let tbn = mat3x3<f32>(t * inv_max, b * inv_max, n);
    return safe_normalize(tbn * map_n, n);
}

fn apply_uv_transform(uv: vec2<f32>, xform: vec4<f32>, rotation: f32) -> vec2<f32> {
    let su = uv.x * xform.z;
    let sv = uv.y * xform.w;
    if (abs(rotation) < 1e-6) {
        return vec2<f32>(su + xform.x, sv + xform.y);
    }
    let c = cos(rotation);
    let s = sin(rotation);
    // glTF KHR_texture_transform: T(offset) * R(rotation) * S(scale) * uv
    return vec2<f32>(su * c + sv * s + xform.x, -su * s + sv * c + xform.y);
}

fn perturb_normal_explicit(n: vec3<f32>, tangent: vec4<f32>, normal_sample: vec3<f32>, scale: f32) -> vec3<f32> {
    let map_n = (normal_sample * 2.0 - vec3<f32>(1.0)) * vec3<f32>(scale, scale, 1.0);
    // Gram-Schmidt orthogonalization preserves MikkTSpace tangent handedness.
    let t = safe_normalize(tangent.xyz - n * dot(n, tangent.xyz), vec3<f32>(1.0, 0.0, 0.0));
    let b = cross(n, t) * tangent.w;
    let tbn = mat3x3<f32>(t, b, n);
    return safe_normalize(tbn * map_n, n);
}

fn sample_shadow_tile_vp(light_vp: mat4x4<f32>, world_pos: vec3<f32>, tile_idx: u32, depth_bias: f32) -> f32 {
    let light_clip = light_vp * vec4<f32>(world_pos, 1.0);
    if (light_clip.w <= 0.0001) {
        return 1.0;
    }
    let ndc = light_clip.xyz / light_clip.w;
    let tile_uv = vec2<f32>(ndc.x * 0.5 + 0.5, 1.0 - (ndc.y * 0.5 + 0.5));
    // Outside this tile the receiver is fully lit. Avoid all nine depth reads.
    let in_bounds = tile_uv.x >= 0.0 && tile_uv.x <= 1.0 && tile_uv.y >= 0.0 && tile_uv.y <= 1.0 && ndc.z >= 0.0 && ndc.z <= 1.0;
    if (!in_bounds) {
        return 1.0;
    }
    let depth = ndc.z - depth_bias;

    let atlas_w = SHADOW_TILE_SIZE * SHADOW_ATLAS_TILES;
    let texel = vec2<f32>(1.0 / atlas_w, 1.0 / SHADOW_TILE_SIZE);
    let tile_u_min = f32(tile_idx) / SHADOW_ATLAS_TILES;
    let tile_u_max = f32(tile_idx + 1u) / SHADOW_ATLAS_TILES;
    let base_atlas_uv = vec2<f32>(tile_u_min + tile_uv.x / SHADOW_ATLAS_TILES, tile_uv.y);

    let min_uv = vec2<f32>(tile_u_min + texel.x, texel.y);
    let max_uv = vec2<f32>(tile_u_max - texel.x, 1.0 - texel.y);
    let lo = clamp(base_atlas_uv - texel, min_uv, max_uv);
    let mid = clamp(base_atlas_uv, min_uv, max_uv);
    let hi = clamp(base_atlas_uv + texel, min_uv, max_uv);
    let ref_depth = clamp(depth, 0.0, 1.0);
    var sum = 0.0;
    sum += textureSampleCompareLevel(t_shadow, s_shadow, vec2<f32>(lo.x, lo.y), ref_depth);
    sum += textureSampleCompareLevel(t_shadow, s_shadow, vec2<f32>(mid.x, lo.y), ref_depth);
    sum += textureSampleCompareLevel(t_shadow, s_shadow, vec2<f32>(hi.x, lo.y), ref_depth);
    sum += textureSampleCompareLevel(t_shadow, s_shadow, vec2<f32>(lo.x, mid.y), ref_depth);
    sum += textureSampleCompareLevel(t_shadow, s_shadow, vec2<f32>(mid.x, mid.y), ref_depth);
    sum += textureSampleCompareLevel(t_shadow, s_shadow, vec2<f32>(hi.x, mid.y), ref_depth);
    sum += textureSampleCompareLevel(t_shadow, s_shadow, vec2<f32>(lo.x, hi.y), ref_depth);
    sum += textureSampleCompareLevel(t_shadow, s_shadow, vec2<f32>(mid.x, hi.y), ref_depth);
    sum += textureSampleCompareLevel(t_shadow, s_shadow, vec2<f32>(hi.x, hi.y), ref_depth);
    return sum / 9.0;
}

fn sample_cascade_tile(world_pos: vec3<f32>, cascade_idx: u32, bias: f32) -> f32 {
    return sample_shadow_tile_vp(
        u_camera.cascade_vp[cascade_idx],
        world_pos,
        cascade_idx,
        bias * (1.0 + f32(cascade_idx) * 0.5),
    );
}

fn sample_spot_shadow_pcf(world_pos: vec3<f32>) -> f32 {
    return sample_shadow_tile_vp(
        u_camera.spot_vp,
        world_pos,
        3u,
        u_camera.spot_shadow_info.z,
    );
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

fn shade_surface(in: VertexOutput, is_front: bool, base: vec4<f32>, tint: vec4<f32>, strength: f32) -> vec4<f32> {
    // The mask is uniform across a draw, so implicit derivatives remain valid.
    // Zero preserves full sampling for callers supplying their own textures.
    let fallback = select(u32(u_material.clearcoat_params.w), FIXED_MAPS, FIXED_MAPS < 256u);
    let uv_albedo = apply_uv_transform(in.uv, u_material.uv_transforms[0], u_material.uv_rotations.x);
    let uv_normal = apply_uv_transform(in.uv, u_material.uv_transforms[1], u_material.uv_rotations.y);
    let uv_orm = apply_uv_transform(in.uv, u_material.uv_transforms[2], u_material.uv_rotations.z);
    let uv_emissive = apply_uv_transform(in.uv, u_material.uv_transforms[3], u_material.uv_rotations.w);

    var tex_albedo = vec4<f32>(1.0);
    var tex_orm = vec3<f32>(1.0);
    var tex_emissive = vec3<f32>(1.0);
    if ((fallback & 1u) == 0u) {
        tex_albedo = textureSample(t_albedo, s_material, uv_albedo);
    }
    if ((fallback & 4u) == 0u) {
        tex_orm = textureSample(t_orm, s_material, uv_orm).rgb;
    }
    if ((fallback & 8u) == 0u) {
        if ((fallback & 16u) != 0u) {
            tex_emissive = tex_albedo.rgb;
        } else {
            tex_emissive = textureSample(t_emissive, s_material, uv_emissive).rgb;
        }
    }

    // Compute screen-space normal derivatives BEFORE alpha-mask discard to uphold WGSL uniformity.
    let normal_scale = u_material.pbr_params.y;
    let raw_n = safe_normalize(in.world_normal, vec3<f32>(0.0, 1.0, 0.0));
    let geom_n = select(-raw_n, raw_n, is_front);
    var n: vec3<f32>;
    if ((fallback & 2u) == 0u) {
        // Evaluate implicit screen-space derivatives in uniform control flow (before any per-vertex tangent branch).
        let dp1 = dpdx(in.world_pos);
        let dp2 = dpdy(in.world_pos);
        let duv1 = dpdx(uv_normal);
        let duv2 = dpdy(uv_normal);
        var tex_normal = vec3<f32>(128.0 / 255.0, 128.0 / 255.0, 1.0);
        if ((fallback & 32u) == 0u) {
            tex_normal = textureSample(t_normal, s_material, uv_normal).xyz;
        }
        if (abs(in.world_tangent.w) > 0.5) {
            let geom_t = vec4<f32>(select(-in.world_tangent.xyz, in.world_tangent.xyz, is_front), in.world_tangent.w);
            n = perturb_normal_explicit(geom_n, geom_t, tex_normal, normal_scale);
        } else {
            n = perturb_normal_from_derivs(geom_n, dp1, dp2, duv1, duv2, tex_normal, normal_scale);
        }
    } else {
        // A zero-scale default normal contributes exactly the third TBN column.
        n = safe_normalize(geom_n, geom_n);
    }

    let base_rgba = base * tex_albedo;
    var shading = in.color;
    var pigment = base_rgba.rgb;
    if ((fallback & 64u) != 0u) {
        shading = vec3<f32>(in.color.r);
        if (tint.w > 0.0) {
            let luma = dot(tex_albedo.rgb, vec3<f32>(0.299, 0.587, 0.114));
            let detail = mix(0.7, 1.15, clamp(luma * 4.0, 0.0, 1.0));
            let fade = smoothstep(tint.w - 0.025, tint.w + 0.025, in.color.b);
            pigment = mix(pigment, tint.rgb * detail, strength * (1.0 - fade));
        }
    }
    let albedo = pigment * shading;
    let emissive = u_material.emissive_metallic.rgb * tex_emissive * shading;

    // KHR_materials_unlit: bypass lighting, IBL, and shadows while preserving alpha & UV transforms.
    if ((fallback & 128u) != 0u) {
        return vec4<f32>(albedo + emissive, base_rgba.a);
    }
    let metallic = clamp(u_material.emissive_metallic.w * tex_orm.b, 0.0, 1.0);
    let roughness = clamp(u_material.pbr_params.x * tex_orm.g, 0.04, 1.0);
    let ao = mix(1.0, tex_orm.r, clamp(u_material.pbr_params.z, 0.0, 1.0));
    let clearcoat = select(0.0, clamp(u_material.clearcoat_params.x, 0.0, 1.0), COATED);
    let clearcoat_roughness = clamp(u_material.clearcoat_params.y, 0.04, 1.0);

    let v = safe_normalize(u_camera.camera_pos.xyz - in.world_pos, vec3<f32>(0.0, 0.0, 1.0));
    let ndotv = max(dot(n, v), 0.001);

    let f0 = mix(vec3<f32>(0.04), albedo, metallic);
    var shadow_factor = 1.0;
    var spot_shadow_factor = 1.0;
    if (u_lights.shadow_params.x > 0.5) {
        shadow_factor = sample_csm_shadow_pcf(in.world_pos, u_lights.shadow_params.y);
        if (u_camera.spot_shadow_info.x > 0.5) {
            spot_shadow_factor = sample_spot_shadow_pcf(in.world_pos);
        }
    }

    var lo = vec3<f32>(0.0);
    let light_count = select(u32(clamp(u_lights.ambient_count.w, 0.0, 4.0)), FIXED_SUNS, FIXED_SUNS != 0u);

    for (var i: u32 = 0u; i < 4u; i = i + 1u) {
        if (i >= light_count) {
            break;
        }
        let light = u_lights.lights[i];
        let is_directional = FIXED_SUNS != 0u || light.pos_type.w < 0.5;
        let is_spot = FIXED_SUNS == 0u && light.pos_type.w > 1.5;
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

        let ndotl = dot(n, l);
        if (ndotl <= 0.0) { continue; }
        let h = safe_normalize(v + l, n);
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
        var vis = 1.0;
        if (i == 0u && is_directional) {
            vis = shadow_factor;
        } else if (is_spot && u_camera.spot_shadow_info.x > 0.5 && i == u32(u_camera.spot_shadow_info.y)) {
            vis = spot_shadow_factor;
        }
        lo = lo + ((diffuse + spec) * base_attenuation + coat_brdf) * radiance * ndotl * vis;
    }
    // End direct lighting.

    let reflected_uv = dir_to_equirect_uv(reflect(-v, n));
    let f_ibl = fresnel_schlick_roughness(ndotv, f0, roughness);
    let kd_ibl = (vec3<f32>(1.0) - f_ibl) * (1.0 - metallic);
    let prefiltered = textureSampleLevel(t_env_prefilter, s_ibl, reflected_uv, roughness * 4.0).rgb * IBL_HDR_SCALE;
    let irradiance = textureSampleLevel(t_env_prefilter, s_ibl, dir_to_equirect_uv(n), 4.0).rgb * IBL_HDR_SCALE;
    let brdf = textureSampleLevel(t_brdf_lut, s_ibl, vec2<f32>(ndotv, roughness), 0.0).rg;
    var ibl_spec = prefiltered * (f_ibl * brdf.x + brdf.y);
    var ibl_coat_atten = vec3<f32>(1.0);
    if (clearcoat > 0.001) {
        let coat_prefiltered = textureSampleLevel(t_env_prefilter, s_ibl, reflected_uv, clearcoat_roughness * 4.0).rgb * IBL_HDR_SCALE;
        let coat_f = fresnel_schlick_roughness(ndotv, vec3<f32>(0.04), clearcoat_roughness) * clearcoat;
        ibl_coat_atten = vec3<f32>(1.0) - coat_f;
        ibl_spec = ibl_spec * ibl_coat_atten + coat_prefiltered * coat_f;
    }
    let env_diff = irradiance * albedo * kd_ibl * ibl_coat_atten * 0.65;
    let ibl = (env_diff + ibl_spec) * u_lights.shadow_params.z * ao;

    let ambient = albedo * u_lights.ambient_count.rgb * ao;
    let color = ambient + ibl + lo + emissive;

    return vec4<f32>(color, base_rgba.a);
}

fn shade_material(in: VertexOutput, front: bool) -> vec4<f32> {
    if ((u32(u_material.clearcoat_params.w) & 64u) == 0u) {
        return shade_surface(in,front,u_material.base_color,vec4<f32>(0.0),1.0);
    }
    // Index the source buffer directly. Passing an entire array by value
    // can force a private copy for each fragment on mobile GPUs.
    let id = u32(clamp(round(in.color.g), 0.0, 9.0));
    let row = (id - 1u) & 3u;
    var tint = vec4<f32>(0.0);
    var strength = 1.0;
    if (id >= 1u && id <= 4u) {
        tint = u_material.regions[row];
    } else if (id >= 5u && id <= 8u) {
        tint = u_material.layers[row];
        strength = u_material.layers[4][row];
    }
    return shade_surface(in,front,u_material.base_color,tint,strength);
}

// Keep discard out of the opaque/blended call graph for early depth tests.
// Masked materials and external users keep the original cutoff semantics.
@fragment
fn fs_unmasked(in: VertexOutput, @builtin(front_facing) is_front: bool) -> @location(0) vec4<f32> {
    return shade_material(in, is_front);
}

@fragment
fn fs_main(in: VertexOutput, @builtin(front_facing) is_front: bool) -> @location(0) vec4<f32> {
    let color = shade_material(in, is_front);
    let alpha_cutoff = u_material.pbr_params.w;
    if (alpha_cutoff >= 0.0 && color.a < alpha_cutoff) {
        discard;
    }
    return color;
}
