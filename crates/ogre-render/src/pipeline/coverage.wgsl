// Stable compaction of the full indexed triangle stream for single-sample color.
// Keep the complete mesh for shadows. No depth guesses or area/LOD cutoffs.
override HALF_WIDTH: f32 = 640.0;
override HALF_HEIGHT: f32 = 360.0;
override MARGIN: f32 = 0.07;
override FUSED: bool = false;
struct Camera { view_projection: mat4x4<f32> }
struct Row { offsets: vec4<u32>, paint: array<vec4<f32>, 18> }
// Scalar mask words permit a 20-byte stride instead of a padded 32-byte block.
struct Block { mask: array<u32, 4>, offset: u32 }
struct Draw { count: u32, instances: u32, first: u32, base: u32, first_instance: u32 }
struct Scratch {
    commands: array<Draw, 32>,
    counts: array<atomic<u32>, 32>,
    blocks: array<Block>,
}
@group(0) @binding(0) var<uniform> camera: Camera;
@group(0) @binding(1) var<uniform> rows: array<Row,32>;
@group(0) @binding(2) var<storage, read> positions: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read> source: array<u32>;
@group(0) @binding(4) var<storage, read_write> temp: Scratch;
@group(0) @binding(5) var<storage, read_write> output: array<u32>;

// Check the four candidate centers at once. A pixel on a rasterized
// triangle must be within its original convex hull expanded by the
// maximum vertex snap. Project that expansion onto each edge normal.
fn edge(a: vec2<f32>, b: vec2<f32>, c: vec2<f32>, samples: vec4<f32>) -> vec4<bool> {
    let n = vec2<f32>(a.y - b.y, b.x - a.x);
    let d = (samples.xzxz - a.x) * n.x + (samples.yyww - a.y) * n.y;
    let radius = (abs(n.x) + abs(n.y)) * MARGIN;
    let side = dot(n,c-a);
    return (d <= vec4<f32>(max(0.0,side)+radius)) & (d >= vec4<f32>(min(0.0,side)-radius));
}

// A one-pixel bounding box repeats the exact same test in all four lanes.
// Keep its scalar edge math identical to edge(), including the guard band.
fn hits_edge(a: vec2<f32>, b: vec2<f32>, c: vec2<f32>, sample: vec2<f32>) -> bool {
    let n = vec2<f32>(a.y - b.y, b.x - a.x);
    let d = (sample.x - a.x) * n.x + (sample.y - a.y) * n.y;
    let radius = (abs(n.x) + abs(n.y)) * MARGIN;
    let side = dot(n,c-a);
    return (d <= max(0.0,side)+radius) & (d >= min(0.0,side)-radius);
}

// ShadowCache places the normal stream immediately after each actor's world
// positions. A reflected actor shares both offsets, but its projection differs.
// Reserve the original index count in words per actor, including sparse meshes.
fn cache_count(base: vec4<u32>, words: u32) -> u32 {
    let vertices = base.y - base.x;
    if (base.y <= base.x || base.y > arrayLength(&positions) || vertices > words / 2u) {
        return 0u;
    }
    return vertices;
}

// Coordinates relative to the center of an even-sized viewport. Either Y
// convention has the same half-integer sample grid. The sentinel is outside
// the valid projected range of [-1024,1024] and needs no extra storage.
const CLIPPED: f32 = 2048.0;
fn screen_position(vertex: u32, base: vec4<u32>) -> vec2<f32> {
    let mirror = vec4<f32>(1.0,select(1.0,-1.0,(base.w & 1u) != 0u),1.0,1.0);
    let clip = camera.view_projection * (positions[base.x + vertex] * mirror);
    if (clip.w < 0.01 || any(abs(clip.xyz) > clip.www) || clip.z < 0.0) {
        return vec2<f32>(CLIPPED,0.0);
    }
    return clip.xy / clip.w * vec2<f32>(HALF_WIDTH, HALF_HEIGHT);
}

@compute @workgroup_size(128)
fn project(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) grid: vec3<u32>) {
    // This also runs for sparse meshes that use direct projection.
    if (gid.x == 0u) { atomicStore(&temp.counts[gid.y], 0u); }
    let base = rows[gid.y].offsets;
    let words = arrayLength(&source);
    let count = cache_count(base,words);
    // The dispatch covers the source triangle count. Stride for meshes with
    // more vertices than triangles. In the parade each vertex is visited once.
    for (var vertex = gid.x; vertex < count; vertex += grid.x * 128u) {
        let xy = bitcast<vec2<u32>>(screen_position(vertex,base));
        let dst = gid.y * words + vertex * 2u;
        output[dst] = xy.x;
        output[dst+1u] = xy.y;
    }
}

fn cached_position(start: u32, vertex: u32) -> vec2<f32> {
    let i = start + vertex * 2u;
    return bitcast<vec2<f32>>(vec2<u32>(output[i],output[i+1u]));
}

fn visible(i: u32, instance: u32) -> bool {
    let base = rows[instance].offsets;
    let words = arrayLength(&source);
    let a = source[i];
    let b = source[i+1u];
    let c = source[i+2u];
    var v0: vec2<f32>;
    var v1: vec2<f32>;
    var v2: vec2<f32>;
    if (!FUSED && max(a,max(b,c)) < cache_count(base,words)) {
        let start = instance * words;
        v0 = cached_position(start,a);
        v1 = cached_position(start,b);
        v2 = cached_position(start,c);
    } else {
        // Fused projection also serves the cached path's fallback for
        // sparse meshes and indices outside the reported vertex span.
        v0 = screen_position(a,base);
        v1 = screen_position(b,base);
        v2 = screen_position(c,base);
    }
    if (v0.x == CLIPPED || v1.x == CLIPPED || v2.x == CLIPPED) { return true; }
    // Expand for device rasterization precision and projection error.
    let low = ceil(min(v0,min(v1,v2)) - (0.5 + MARGIN));
    let high = floor(max(v0,max(v1,v2)) - (0.5 - MARGIN));
    if (any(low > high)) { return false; }
    if (all(low == high)) {
        let sample = low + 0.5;
        return hits_edge(v0,v1,v2,sample) && hits_edge(v1,v2,v0,sample) && hits_edge(v2,v0,v1,sample);
    }
    // Retain larger footprints. The common case spans 1 or 2 columns/rows.
    if (any(high - low > vec2<f32>(1.0))) { return true; }
    let samples = vec4<f32>(low, high) + 0.5;
    return any(edge(v0,v1,v2,samples) & edge(v1,v2,v0,samples) & edge(v2,v0,v1,samples));
}

var<workgroup> votes: array<atomic<u32>,4>;
@compute @workgroup_size(128)
fn classify(@builtin(global_invocation_id) gid: vec3<u32>,
            @builtin(local_invocation_index) lid: u32,
            @builtin(workgroup_id) group: vec3<u32>,
            @builtin(num_workgroups) grid: vec3<u32>) {
    let i = gid.x * 3u;
    if (i < arrayLength(&source) && visible(i, gid.y)) {
        atomicOr(&votes[lid >> 5u], 1u << (lid & 31u));
    }
    workgroupBarrier();
    if (lid == 0u) {
        let block = group.y * grid.x + group.x;
        let mask = vec4<u32>(atomicLoad(&votes[0]),atomicLoad(&votes[1]),
                             atomicLoad(&votes[2]),atomicLoad(&votes[3]));
        let n = dot(countOneBits(mask), vec4<u32>(1u));
        temp.blocks[block] = Block(array<u32, 4>(mask.x, mask.y, mask.z, mask.w), n);
        // Only the count is unordered. No atomic reservation can reorder
        // triangles. A nonempty block performs one addition for 128 lanes.
        if (n > 0u) { atomicAdd(&temp.counts[group.y], n * 3u); }
    }
}

// Up to 1024 blocks per actor. A prefix sum preserves order, including
// equal-depth ties on the two-sided mane, without an atomic append counter.
var<workgroup> totals: array<u32,256>;
@compute @workgroup_size(128)
fn scan(@builtin(local_invocation_index) lane: u32, @builtin(workgroup_id) group: vec3<u32>,
        @builtin(num_workgroups) grid: vec3<u32>) {
    let count = arrayLength(&source);
    let blocks = (count + 383u) / 384u;
    let start = lane * 8u;
    let base = group.y * blocks;
    var sum = 0u;
    var local: array<u32,8>;
    for (var j = 0u; j < 8u && start + j < blocks; j++) {
        local[j] = sum;
        sum += temp.blocks[base + start + j].offset;
    }
    // Ping-pong the prefix rows. A round never overwrites another lane's
    // inputs, so only one barrier per step is required. Keep this lane's
    // accumulated value in a register through the last step.
    var row = 0u;
    var inclusive = sum;
    for (var delta = 1u; delta < 128u; delta *= 2u) {
        totals[row + lane] = inclusive;
        workgroupBarrier();
        if (lane >= delta) { inclusive += totals[row + lane - delta]; }
        row ^= 128u;
    }
    let out_start = 3u * (inclusive - sum);
    for (var j = 0u; j < 8u && start + j < blocks; j++) {
        temp.blocks[base + start + j].offset = out_start + 3u * local[j];
    }
    // Classification has finished for every actor. The lead of each
    // material group builds its disjoint command range during this same
    // dispatch, independent of other workgroups' local prefix scans.
    let lead = group.y;
    if (lane == 0u && (rows[lead].offsets.w >> 1u) == lead) {
        let first = lead * count;
        var total = 0u;
        for (var i = lead; i < grid.y; i++) {
            if ((rows[i].offsets.w >> 1u) != lead) { break; }
            // The lead exclusively owns each row after classify. Without a
            // project dispatch, reset counts for the next frame here. The
            // first dispatch sees WebGPU's zero-initialized storage.
            var n: u32;
            if (FUSED) {
                n = atomicExchange(&temp.counts[i], 0u);
            } else {
                n = atomicLoad(&temp.counts[i]);
            }
            temp.commands[i] = Draw(n, 1u, first + total, 0u, 0u);
            total += n;
        }
        temp.commands[lead].count = total;
    }
}

// Each thread handles one byte of the visibility mask. A stable exclusive
// population count gives this byte its destination range. Empty bytes need
// no index reads. A partial final byte has zero high bits from classification.
@compute @workgroup_size(128)
fn emit(@builtin(global_invocation_id) gid: vec3<u32>) {
    let count = arrayLength(&source);
    let start = gid.x * 8u;
    if (start * 3u >= count) { return; }
    let blocks = (count + 383u) / 384u;
    let id = gid.y * blocks + (start >> 7u);
    let word = (start >> 5u) & 3u;
    let shift = start & 31u;
    let mask = temp.blocks[id].mask[word];
    var bits = (mask >> shift) & 255u;
    if (bits == 0u) { return; }
    var preceding = countOneBits(mask & ((1u << shift) - 1u));
    for (var i = 0u; i < word; i++) {
        preceding += countOneBits(temp.blocks[id].mask[i]);
    }
    var dst = temp.commands[gid.y].first + temp.blocks[id].offset + 3u * preceding;
    let actor = gid.y << 20u;
    while (bits != 0u) {
        let src = (start + firstTrailingBit(bits)) * 3u;
        output[dst] = actor | source[src];
        output[dst+1u] = actor | source[src+1u];
        output[dst+2u] = actor | source[src+2u];
        dst += 3u;
        bits &= bits - 1u;
    }
}
