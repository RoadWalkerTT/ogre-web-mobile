// Rigid mesh, no skin, explicit tangent or displacements. Use the same
// projection and shading functions as the normal opaque pipeline.
struct PaintedVertex {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) color: vec3<f32>,
    @location(4) world_tangent: vec4<f32>,
    @location(5) @interpolate(flat) base: vec4<f32>,
};

@vertex
fn vs_painted(in: VertexInput, inst: InstanceInput) -> PaintedVertex {
    let rigid = LocalPose(vec4<f32>(in.position, 1.0), in.normal, vec4<f32>(0.0));
    let v = project_pose(rigid, in.uv, in.color_tangent.xyz, inst);
    return PaintedVertex(v.clip_position, v.world_pos, v.world_normal, v.uv, v.color, v.world_tangent, inst.blend_a);
}

@fragment
fn fs_painted(in: VertexOutput, @location(5) @interpolate(flat) base: vec4<f32>,
              @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    return shade_surface(in, front, base, vec4<f32>(0.0), 1.0);
}
