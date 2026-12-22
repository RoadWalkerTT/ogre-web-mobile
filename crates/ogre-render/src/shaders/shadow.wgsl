// OgreWM Directional Shadow Map Depth Shader (WGSL)
// Shares the same Skinned Vertex + Instance buffer layout as pbr.wgsl so animated skeletons cast shadows.

struct CameraUniform {
    view_proj: mat4x4<f32>,
    light_view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
};

struct SkinUniform {
    joints: array<mat4x4<f32>, 64>,
};

@group(0) @binding(0) var<uniform> u_camera: CameraUniform;
@group(0) @binding(1) var<uniform> u_skin: SkinUniform;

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

@vertex
fn vs_shadow(in: VertexInput, inst: InstanceInput) -> @builtin(position) vec4<f32> {
    let model = mat4x4<f32>(
        inst.model_col0,
        inst.model_col1,
        inst.model_col2,
        inst.model_col3,
    );

    var local_pos = vec4<f32>(in.position, 1.0);
    let w_sum = in.weights.x + in.weights.y + in.weights.z + in.weights.w;
    if (w_sum > 0.0001) {
        let w = in.weights / w_sum;
        let skin_mat = u_skin.joints[min(in.joints.x, 63u)] * w.x
            + u_skin.joints[min(in.joints.y, 63u)] * w.y
            + u_skin.joints[min(in.joints.z, 63u)] * w.z
            + u_skin.joints[min(in.joints.w, 63u)] * w.w;
        local_pos = skin_mat * local_pos;
    }

    let world_pos = model * local_pos;
    return u_camera.light_view_proj * world_pos;
}
