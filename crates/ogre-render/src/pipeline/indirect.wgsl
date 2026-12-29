// A row is the original 112-byte StreamInstance including full paint weights.
struct Row { model: mat4x4<f32>, blend: array<vec4<f32>, 3> }
struct Work {
    args: array<array<u32, 5>, 32>,
    masks: array<vec4<u32>>,
}
@group(0) @binding(0) var<uniform> vp: mat4x4<f32>;
@group(0) @binding(1) var<uniform> jobs: array<vec4<u32>, 160>;
@group(0) @binding(2) var<storage, read> source: array<Row>;
@group(0) @binding(3) var<storage, read_write> scratch: Work;
@group(0) @binding(4) var<storage, read_write> compact: array<Row>;

fn max_abs(m: mat4x4<f32>) -> f32 {
    let a = max(max(abs(m[0]), abs(m[1])), max(abs(m[2]), abs(m[3])));
    return max(max(a.x, a.y), max(a.z, a.w));
}

// The maximum signed distance of ANY vertex inside [-0.5, 0.5]^3.
// Keep boundary boxes, including cases where projection and world
// translation nearly cancel in the vertex shader's two matrix products.
fn support(p: vec4<f32>) -> f32 {
    return p.w + dot(abs(p.xyz), vec3<f32>(0.5));
}

fn visible(model: mat4x4<f32>) -> bool {
    let v = max_abs(vp);
    let m = max_abs(model);
    if (!(v < 1e8 && m < 1e8)) { return true; }
    // Allow 512 single-precision epsilons on the largest product.
    let guard = 0.00006103515625 * max(1.0, v * m);
    let t = transpose(vp * model);
    return !(support(t[3]+t[0]) < -guard || support(t[3]-t[0]) < -guard ||
             support(t[3]+t[1]) < -guard || support(t[3]-t[1]) < -guard ||
             support(t[2]) < -guard || support(t[3]-t[2]) < -guard);
}

var<workgroup> bits: array<atomic<u32>, 4>;
@compute @workgroup_size(128)
fn classify(@builtin(local_invocation_index) lane: u32,
            @builtin(workgroup_id) group: vec3<u32>) {
    // job = [first row, row count, index count, draw slot << 8 | block].
    let job = jobs[group.x];
    let row = (job.w & 255u) * 128u + lane;
    if (row < job.y && visible(source[job.x + row].model)) {
        atomicOr(&bits[lane / 32u], 1u << (lane % 32u));
    }
    workgroupBarrier();
    if (lane == 0u) {
        scratch.masks[group.x] = vec4<u32>(
            atomicLoad(&bits[0]), atomicLoad(&bits[1]),
            atomicLoad(&bits[2]), atomicLoad(&bits[3]));
    }
}

fn total(mask: vec4<u32>) -> u32 {
    return dot(countOneBits(mask), vec4<u32>(1u));
}

// Compute a draw-local prefix over its at most 128 immutable
// masks. A global atomic append would reorder coplanar opaque instances.
var<workgroup> prefix: u32;
@compute @workgroup_size(128)
fn scatter(@builtin(local_invocation_index) lane: u32,
           @builtin(workgroup_id) group: vec3<u32>) {
    let job = jobs[group.x];
    let block = job.w & 255u;
    let mask = scratch.masks[group.x];
    if (lane == 0u) {
        var n = 0u;
        for (var i = group.x - block; i < group.x; i++) { n += total(scratch.masks[i]); }
        prefix = n;
        if ((block + 1u) * 128u >= job.y) {
            scratch.args[job.w >> 8u] = array<u32,5>(job.z, n + total(mask), 0u, 0u, 0u);
        }
    }
    workgroupBarrier();
    let word = lane / 32u;
    let bit = 1u << (lane % 32u);
    if ((mask[word] & bit) != 0u) {
        var index = prefix + countOneBits(mask[word] & (bit - 1u));
        for (var j = 0u; j < word; j++) { index += countOneBits(mask[j]); }
        compact[job.x + index] = source[job.x + block * 128u + lane];
    }
}
