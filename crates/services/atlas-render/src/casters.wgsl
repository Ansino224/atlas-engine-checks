import atlas::lit_common;
// The passes that only write depth, the same for every material: the sun's shadow
// (`shadow.rs`) and the depth prepass of the contact shadows (`contact.rs`). This file imports
// `shader.wgsl` (`atlas::lit_common`) for its globals.

// The shadow pass: casters at the light's camera-relative clip position, depth only. Each
// cascade binds a block whose first matrix is its own (the frame's globals for the first).
struct ShadowIn {
    @location(0) position: vec3<f32>,
    @location(2) model0: vec4<f32>,
    @location(3) model1: vec4<f32>,
    @location(4) model2: vec4<f32>,
    @location(5) model3: vec4<f32>,
    @location(10) normal2: vec4<f32>,
};

@vertex
fn vs_shadow(in: ShadowIn) -> @builtin(position) vec4<f32> {
    let model = placed(mat4x4<f32>(in.model0, in.model1, in.model2, in.model3), in.normal2.w);
    return globals.shadow_view_proj[0] * model * vec4<f32>(in.position, 1.0);
}

@fragment
fn fs_shadow() {
}

// The depth prepass of the contact shadows (`contact.rs`): the opaque casters at the camera's
// clip position, depth only, with `fs_shadow`.
@vertex
fn vs_prepass(in: ShadowIn) -> @builtin(position) vec4<f32> {
    let model = placed(mat4x4<f32>(in.model0, in.model1, in.model2, in.model3), in.normal2.w);
    return globals.view_proj * model * vec4<f32>(in.position, 1.0);
}
