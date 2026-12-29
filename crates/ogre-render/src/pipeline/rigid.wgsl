// Appended to pbr.wgsl and paint.wgsl. Keep the existing stream offsets
// and colour precision while omitting joints, weights and displacements.
struct RigidInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(9) color: vec4<f32>,
    @location(5) col0: vec4<f32>,
    @location(6) col1: vec4<f32>,
    @location(7) col2: vec4<f32>,
    @location(8) col3: vec4<f32>,
};

fn project_rigid(in: RigidInput) -> VertexOutput {
    let zero = vec4<f32>(0.0);
    let pose = LocalPose(vec4<f32>(in.position, 1.0), in.normal, zero);
    let inst = InstanceInput(in.col0, in.col1, in.col2, in.col3, zero, zero, zero);
    return project_pose(pose, in.uv, in.color.xyz, inst);
}

@vertex
fn vs_rigid(in: RigidInput) -> VertexOutput {
    return project_rigid(in);
}

@vertex
fn vs_rigid_painted(in: RigidInput, @location(12) base: vec4<f32>) -> PaintedVertex {
    let v = project_rigid(in);
    return PaintedVertex(v.clip_position, v.world_pos, v.world_normal, v.uv, v.color, v.world_tangent, base);
}

struct AffineInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(9) color: vec4<f32>,
    @location(5) a: vec4<f32>,
    @location(6) b: vec4<f32>,
    @location(7) c: vec4<f32>,
};

fn project_affine(in: AffineInput) -> VertexOutput {
    // Keep the homogeneous row live. Folding it into literals changes
    // projected edge and depth rounding on some WebGL drivers.
    let ortho = u_camera.cascade_vp[0];
    return project_rigid(RigidInput(in.position, in.normal, in.uv, in.color,
        vec4<f32>(in.a.xyz, ortho[0].w), vec4<f32>(in.b.xyz, ortho[1].w),
        vec4<f32>(in.c.xyz, ortho[2].w), vec4<f32>(in.a.w, in.b.w, in.c.w, ortho[3].w)));
}

@vertex
fn vs_affine(in: AffineInput) -> VertexOutput {
    return project_affine(in);
}

@vertex
fn vs_affine_painted(in: AffineInput, @location(12) base: vec4<f32>) -> PaintedVertex {
    let v = project_affine(in);
    return PaintedVertex(v.clip_position, v.world_pos, v.world_normal, v.uv, v.color, v.world_tangent, base);
}
