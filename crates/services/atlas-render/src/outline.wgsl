// The outline pass (`outline.rs`): the outlined meshes are drawn flat into a mask (colour and
// width per pixel, the last one queued on top), then a full-screen pass colours every pixel
// outside the mask that lies within the width of a masked pixel, so the outline follows the
// silhouette and never covers the object.

// Must match the layout of the globals in `shader.wgsl`: the same buffer is bound.
struct Globals {
    view_proj: mat4x4<f32>,
    light: vec4<f32>,
    grade: vec4<f32>,
};
@group(0) @binding(0) var<uniform> globals: Globals;
// The mask, read by the full-screen pass only.
@group(0) @binding(1) var mask: texture_2d<f32>;

// Must match `MAX_OUTLINE_WIDTH` in `outline.rs`: the mask's alpha is the width over it.
const MAX_WIDTH: f32 = 4.0;
// The farthest pixel looked at, the widest outline rounded up.
const REACH: i32 = 4;

struct MaskIn {
    @location(0) position: vec3<f32>,
    @location(1) model0: vec4<f32>,
    @location(2) model1: vec4<f32>,
    @location(3) model2: vec4<f32>,
    @location(4) model3: vec4<f32>,
    @location(5) mark: vec4<f32>,
};

struct MaskOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(flat) mark: vec4<f32>,
};

@vertex
fn vs_mask(in: MaskIn) -> MaskOut {
    let model = mat4x4<f32>(in.model0, in.model1, in.model2, in.model3);
    var out: MaskOut;
    out.clip = globals.view_proj * (model * vec4<f32>(in.position, 1.0));
    out.mark = in.mark;
    return out;
}

@fragment
fn fs_mask(in: MaskOut) -> @location(0) vec4<f32> {
    return in.mark;
}

@vertex
fn vs_full(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs_edge(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let size = vec2<i32>(textureDimensions(mask));
    let here = vec2<i32>(at.xy);
    if (textureLoad(mask, here, 0).a > 0.0) {
        discard;
    }
    var color = vec3<f32>(0.0);
    var cover = 0.0;
    for (var dy = -REACH; dy <= REACH; dy += 1) {
        for (var dx = -REACH; dx <= REACH; dx += 1) {
            let p = here + vec2<i32>(dx, dy);
            if (any(p < vec2<i32>(0)) || any(p >= size)) {
                continue;
            }
            let m = textureLoad(mask, p, 0);
            if (m.a <= 0.0) {
                continue;
            }
            let d = length(vec2<f32>(f32(dx), f32(dy)));
            let c = clamp(m.a * MAX_WIDTH + 0.5 - d, 0.0, 1.0);
            if (c > cover) {
                cover = c;
                color = m.rgb;
            }
        }
    }
    if (cover <= 0.0) {
        discard;
    }
    return vec4<f32>(color, cover);
}
