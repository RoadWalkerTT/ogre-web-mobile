// Appended to pbr.wgsl on compute-capable devices. Only the skin uniform
// (binding 4) and bindings 8–10 are used by the single-pose entry points.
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

@group(0) @binding(8) var<storage, read> source: array<vec2<u32>>;
@group(0) @binding(9) var<storage, read_write> positions: array<vec4<f32>>;
@group(0) @binding(10) var<uniform> work: ShadowWork;

// 120-byte StreamVertex has 8-byte alignment between vertices. Pair the
// reads so the device can fetch each word once, including the position /
// normal boundary. Delta tags and their xyz payload stay bit-exact.
fn read_pairs(i: u32) -> vec4<u32> {
    return vec4<u32>(source[i], source[i+1u]);
}

fn read_vertex(i: u32, shared_pose: bool, attributes: bool) -> VertexInput {
    let offset = i * 15u;
    let joints = source[offset + 4u];
    let pn = bitcast<vec4<f32>>(read_pairs(offset));
    var v: VertexInput;
    v.position = pn.xyz;
    if (shared_pose) {
        v.normal = vec3<f32>(pn.w, bitcast<vec2<f32>>(source[offset + 2u]));
        v.uv = bitcast<vec2<f32>>(source[offset + 3u]);
        if (attributes) {
            v.color_tangent = bitcast<vec4<f32>>(read_pairs(offset + 7u));
        }
    }
    v.joints = vec4<u32>(joints.x & 65535u, joints.x >> 16u, joints.y & 65535u, joints.y >> 16u);
    v.weights = bitcast<vec4<f32>>(read_pairs(offset + 5u));
    v.delta_a = read_pairs(offset + 9u);
    v.delta_b = read_pairs(offset + 11u);
    v.delta_c = read_pairs(offset + 13u);
    return v;
}

fn write_pose(i: u32, shared_pose: bool, v: VertexInput) {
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

fn prepare(i: u32, shared_pose: bool) {
    if (i >= work.count) { return; }
    write_pose(i, shared_pose, read_vertex(i, shared_pose, work.layout_kind != 1u));
}

@compute @workgroup_size(64)
fn prepare_shadows(@builtin(global_invocation_id) invocation: vec3<u32>) {
    prepare(invocation.x, false);
}

@compute @workgroup_size(64)
fn prepare_shared(@builtin(global_invocation_id) invocation: vec3<u32>) {
    prepare(invocation.x, true);
}

// One job per actor. Match the existing 256-byte dynamic uniform stride
// so the same upload also serves the per-job fallback. No CPU palette copy.
struct ActorWork {
    task: ShadowWork,
    skin: u32,
    active_jobs: u32, // row zero, fits before the aligned padding
    padding: array<vec4<u32>, 7>,
}
@group(0) @binding(11) var<uniform> actor_jobs: array<ActorWork,32>;
@group(0) @binding(12) var<storage, read> actor_skins: array<SkinUniform>;
var<private> actor_row: u32;
var<private> actor_skin: u32;

@compute @workgroup_size(64)
fn prepare_crowd(@builtin(global_invocation_id) invocation: vec3<u32>) {
    actor_row = invocation.y;
    actor_skin = actor_jobs[invocation.y].skin;
    prepare(invocation.x, true);
}

// Transpose the 2D dispatch so neighbouring workgroups share the same
// 64 source vertices. Each lane writes only its own actor's output range.
@compute @workgroup_size(64)
fn prepare_tiled_crowd(@builtin(workgroup_id) group: vec3<u32>,
                       @builtin(local_invocation_index) lane: u32) {
    actor_row = group.x;
    actor_skin = actor_jobs[actor_row].skin;
    prepare(group.y * 64u + lane, true);
}

// Shorter Metal tiles reduce the working set of the 120-byte source
// stream. The final partial tile uses prepare's original bounds check.
@compute @workgroup_size(32)
fn prepare_tiled_crowd_32(@builtin(workgroup_id) group: vec3<u32>,
                          @builtin(local_invocation_index) lane: u32) {
    actor_row = group.x;
    actor_skin = actor_jobs[actor_row].skin;
    prepare(group.y * 32u + lane, true);
}

// The host verifies identical source buffers and counts across all jobs.
// Keep one source vertex per lane while each active job writes its own pose.
// Only row zero carries the live length. Later rows can contain stale jobs.
@compute @workgroup_size(64)
fn prepare_shared_crowd(@builtin(workgroup_id) group: vec3<u32>,
                        @builtin(local_invocation_index) lane: u32) {
    let i = group.y * 64u + lane;
    if (i >= actor_jobs[0].task.count) { return; }
    let v = read_vertex(i, true, true);
    for (var row = 0u; row < actor_jobs[0].active_jobs; row += 1u) {
        actor_row = row;
        actor_skin = actor_jobs[row].skin;
        write_pose(i, true, v);
    }
}
