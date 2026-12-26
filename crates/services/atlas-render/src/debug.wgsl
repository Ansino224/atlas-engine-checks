// Debug lines: flat colour, no lighting, no exposure and no tone curve (an overlay shows the
// colour it was given). World positions are camera-relative.

// Must match the layout of the globals in `shader.wgsl`: the same buffer is bound.
struct Globals {
    view_proj: mat4x4<f32>,
    light: vec4<f32>,
    grade: vec4<f32>,
};
@group(0) @binding(0) var<uniform> globals: Globals;

struct VertexIn {
    @location(0) position: vec3<f32>,
    @location(1) color: vec4<f32>,
};

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec4<f32>,
};

@vertex
fn vs(in: VertexIn) -> VertexOut {
    var out: VertexOut;
    out.clip = globals.view_proj * vec4<f32>(in.position, 1.0);
    out.color = in.color;
    return out;
}

@fragment
fn fs(in: VertexOut) -> @location(0) vec4<f32> {
    return in.color;
}

// The part of an overlay that is hidden behind the scene, drawn without a depth test: faint.
@fragment
fn fs_ghost(in: VertexOut) -> @location(0) vec4<f32> {
    return vec4<f32>(in.color.rgb, in.color.a * 0.35);
}
