// Appended to pbr.wgsl on compute-capable devices. Only the skin uniform
// (binding 4) and these three bindings are used by the compute entry points.
struct ShadowWork {
    model: mat4x4<f32>,
    blend_a: vec4<f32>,
    blend_b: vec4<f32>,
    blend_c: vec4<f32>,
    start: u32,
    count: u32,
    pose_start: u32,
    layout_kind: u32, // 0 local, 1 world, 2 world plus shared attributes
};

@group(0) @binding(8) var<storage, read> source: array<u32>;
@group(0) @binding(9) var<storage, read_write> positions: array<vec4<f32>>;
@group(0) @binding(10) var<uniform> work: ShadowWork;

// StreamVertex is tightly packed, unlike a storage struct with vec3 members.
fn read_words(i: u32) -> vec4<u32> {
    return vec4<u32>(source[i], source[i+1u], source[i+2u], source[i+3u]);
}

fn prepare(i: u32, shared_pose: bool) {
    if (i >= work.count) { return; }
    let offset = i * 30u;
    let a = source[offset+8u];
    let b = source[offset+9u];
    var v: VertexInput;
    v.position = bitcast<vec3<f32>>(read_words(offset).xyz);
    if (shared_pose) {
        v.normal = bitcast<vec3<f32>>(read_words(offset + 3u).xyz);
        v.uv = bitcast<vec2<f32>>(read_words(offset + 6u).xy);
        if (work.layout_kind != 1u) {
            v.color_tangent = bitcast<vec4<f32>>(read_words(offset + 14u));
        }
    }
    v.joints = vec4<u32>(a & 65535u, a >> 16u, b & 65535u, b >> 16u);
    v.weights = bitcast<vec4<f32>>(read_words(offset + 10u));
    v.delta_a = read_words(offset + 18u);
    v.delta_b = read_words(offset + 22u);
    v.delta_c = read_words(offset + 26u);
    let inst = InstanceInput(work.model[0], work.model[1], work.model[2], work.model[3],
                             work.blend_a, work.blend_b, work.blend_c);
    let pose = pose_vertex(v, inst);
    positions[work.start + i] = work.model * pose.position;
    if (shared_pose && work.layout_kind != 0u) {
        let m = mat3x3<f32>(work.model[0].xyz, work.model[1].xyz, work.model[2].xyz);
        let normal = safe_normalize(cofactor_mat3(m) * pose.normal, vec3<f32>(0.0, 1.0, 0.0));
        positions[work.pose_start + i] = vec4<f32>(normal, v.uv.x);
        if (work.layout_kind == 2u) {
            positions[work.pose_start + work.count + i] = vec4<f32>(v.uv.y, v.color_tangent.xyz);
        }
    } else if (shared_pose) {
        // 48-byte vertex stream. UV spans the last two vec4s, preserving all
        // original components at full float precision without a second fetch.
        let dst = work.pose_start + 3u * i;
        positions[dst] = pose.position;
        positions[dst + 1u] = vec4<f32>(pose.normal, v.uv.x);
        positions[dst + 2u] = vec4<f32>(v.uv.y, v.color_tangent.xyz);
    }
}

@compute @workgroup_size(64)
fn prepare_shadows(@builtin(global_invocation_id) invocation: vec3<u32>) {
    prepare(invocation.x, false);
}

@compute @workgroup_size(64)
fn prepare_shared(@builtin(global_invocation_id) invocation: vec3<u32>) {
    prepare(invocation.x, true);
}
