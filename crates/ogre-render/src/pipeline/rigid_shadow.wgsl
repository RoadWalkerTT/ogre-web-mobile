// Appended to shadow.wgsl. Keep both multiplications in the original order.
@vertex
fn vs_rigid_shadow(@location(0) position: vec3<f32>,
                   @location(5) col0: vec4<f32>, @location(6) col1: vec4<f32>,
                   @location(7) col2: vec4<f32>, @location(8) col3: vec4<f32>) -> @builtin(position) vec4<f32> {
    let model = mat4x4<f32>(col0, col1, col2, col3);
    return u_cascade.light_view_proj * (model * vec4<f32>(position, 1.0));
}

@vertex
fn vs_affine_shadow(@location(0) position: vec3<f32>,
                    @location(5) a: vec4<f32>, @location(6) b: vec4<f32>,
                    @location(7) c: vec4<f32>) -> @builtin(position) vec4<f32> {
    // Keep the homogeneous row live. Folding it into literals changes
    // projected edge and depth rounding on some WebGL drivers.
    let ortho = u_cascade.light_view_proj;
    let model = mat4x4<f32>(vec4<f32>(a.xyz, ortho[0].w), vec4<f32>(b.xyz, ortho[1].w),
                            vec4<f32>(c.xyz, ortho[2].w), vec4<f32>(a.w, b.w, c.w, ortho[3].w));
    return u_cascade.light_view_proj * (model * vec4<f32>(position, 1.0));
}
