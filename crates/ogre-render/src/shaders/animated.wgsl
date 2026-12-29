// WebGPU vertex pulling. Mesh aliases retain one index buffer. Each instance
// selects its own range of the compute pass, including for mirrored models.
struct Actor {
    offsets: vec4<u32>,
    paint: MaterialUniform,
};
@group(2) @binding(0) var<storage, read> poses: array<vec4<f32>>;
@group(2) @binding(1) var<storage, read> actors: array<Actor>;

struct ActorVarying {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) color: vec3<f32>,
    @location(4) @interpolate(flat) actor: u32,
};
@vertex
fn vs_animated(@builtin(vertex_index) encoded: u32, @builtin(instance_index) instance: u32) -> ActorVarying {
    // Compacted indices encode the actor in their high bits. Prepared meshes
    // are capped at 2^20 vertices. Ordinary indices have zero high bits.
    let vertex = encoded & 0xfffffu;
    let id = instance + (encoded >> 20u);
    return project_actor(vertex, id, actors[id].offsets);
}

// The fixed-function fetch uses the same actor buffer as the paint shader.
// Ordinary indices never need an actor mask or a storage read for offsets.
@vertex
fn vs_animated_instances(@builtin(vertex_index) vertex: u32,
                         @builtin(instance_index) id: u32,
                         @location(0) base: vec4<u32>) -> ActorVarying {
    return project_actor(vertex, id, base);
}

fn project_actor(vertex: u32, id: u32, base: vec4<u32>) -> ActorVarying {
    let p = poses[base.x + vertex];
    let n = poses[base.y + vertex];
    let a = poses[base.z + vertex];
    let sign = select(1.0, -1.0, (base.w & 1u) != 0u);
    let world = p * vec4<f32>(1.0, sign, 1.0, 1.0);
    // Cofactor of diag(1,-1,1) is diag(-1,1,-1).
    let normal = n.xyz * vec3<f32>(sign, 1.0, sign);
    return ActorVarying(u_camera.view_proj * world, world.xyz, normal, vec2<f32>(n.w,a.x), a.yzw, id);
}

@fragment
fn fs_animated(in: ActorVarying, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let v = VertexOutput(in.clip_position,in.world_pos,in.world_normal,in.uv,in.color,vec4<f32>(0.0));
    // Index the source buffer directly. Passing an entire array by value
    // can force a private copy for each fragment on mobile GPUs.
    let id = u32(clamp(round(in.color.g), 0.0, 9.0));
    let row = (id - 1u) & 3u;
    var tint = vec4<f32>(0.0);
    var strength = 1.0;
    if (id >= 1u && id <= 4u) {
        tint = actors[in.actor].paint.regions[row];
    } else if (id >= 5u && id <= 8u) {
        tint = actors[in.actor].paint.layers[row];
        strength = actors[in.actor].paint.layers[4][row];
    }
    return shade_surface(v,front,actors[in.actor].paint.base_color,tint,strength);
}
