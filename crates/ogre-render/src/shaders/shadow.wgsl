// OgreWM Cascaded Shadow Map (CSM) Depth Shader (WGSL)
// Renders each cascade tile via dynamic-offset ShadowCascadeUniform + GPU skinning.

struct ShadowCascadeUniform {
    light_view_proj: mat4x4<f32>,
};

struct SkinUniform {
    joints: array<mat4x4<f32>, 64>,
};

@group(0) @binding(0) var<uniform> u_cascade: ShadowCascadeUniform;
@group(0) @binding(1) var<uniform> u_skin: SkinUniform;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) joints: vec4<u32>,
    @location(4) weights: vec4<f32>,
    @location(10) delta_a: vec4<u32>,
    @location(11) delta_b: vec4<u32>,
    @location(15) delta_c: vec4<u32>,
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

// Each sparse delta names its own weight. Zero in the high byte marks an empty slot.
fn shape_weight(slot: u32, inst: InstanceInput) -> f32 {
    let index = (slot - 1u) & 3u;
    if (slot <= 4u) { return inst.blend_a[index]; }
    if (slot <= 8u) { return inst.blend_b[index]; }
    return inst.blend_c[index];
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

fn shadow_position(in: VertexInput, inst: InstanceInput) -> vec4<f32> {
    let model = mat4x4<f32>(
        inst.model_col0,
        inst.model_col1,
        inst.model_col2,
        inst.model_col3,
    );

    var local_pos = vec4<f32>(in.position, 1.0);
    if (in.delta_a.w != 0u) {
        let weight = shape_weight(in.delta_a.w >> 24u, inst);
        local_pos += vec4<f32>(bitcast<vec3<f32>>(in.delta_a.xyz) * weight, 0.0);
    }
    if (in.delta_b.w != 0u) {
        let weight = shape_weight(in.delta_b.w >> 24u, inst);
        local_pos += vec4<f32>(bitcast<vec3<f32>>(in.delta_b.xyz) * weight, 0.0);
    }
    if (in.delta_c.w != 0u) {
        let weight = shape_weight(in.delta_c.w >> 24u, inst);
        local_pos += vec4<f32>(bitcast<vec3<f32>>(in.delta_c.xyz) * weight, 0.0);
    }
    let w_sum = in.weights.x + in.weights.y + in.weights.z + in.weights.w;
    if (w_sum > 0.0001) {
        let w = in.weights / w_sum;
        let skin_mat = skin_matrix(in.joints, w);
        local_pos = skin_mat * local_pos;
    }

    return model * local_pos;
}

@vertex
fn vs_shadow(in: VertexInput, inst: InstanceInput) -> @builtin(position) vec4<f32> {
    return u_cascade.light_view_proj * shadow_position(in, inst);
}

@vertex
fn vs_prepared(@location(0) world: vec4<f32>) -> @builtin(position) vec4<f32> {
    return u_cascade.light_view_proj * world;
}
