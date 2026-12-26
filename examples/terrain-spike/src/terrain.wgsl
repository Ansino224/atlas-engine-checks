// Both ways to draw the ground. Positions are relative to the cell of the camera, so 32-bit
// floats stay exact far from the corner of the world. Reverse depth without a far plane.

struct Frame {
    cell: vec4<f32>,    // cell of the camera (x, z), samples per row, metres per height step
    eye: vec4<f32>,     // camera from the corner of its cell; its height; w: where a change starts
    right: vec4<f32>,   // axes of the camera, each scaled to clip space
    up: vec4<f32>,
    forward: vec4<f32>, // w: near plane
    lod: vec4<f32>,     // from the eye that picks the levels to the camera; w: range of level 0
}

@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var<storage, read> heights: array<u32>;

struct Corner {
    @builtin(position) clip: vec4<f32>,
    @location(0) from_eye: vec3<f32>,
}

fn corner(from_eye: vec3<f32>) -> Corner {
    let deep = dot(frame.forward.xyz, from_eye);
    let clip = vec4(dot(frame.right.xyz, from_eye), dot(frame.up.xyz, from_eye), frame.forward.w, deep);
    return Corner(clip, from_eye);
}

fn relative(at: vec2<i32>, slide: vec2<f32>, steps: f32) -> vec3<f32> {
    let flat = vec2<f32>(at - vec2<i32>(frame.cell.xy)) - slide - frame.eye.xz;
    return vec3(flat.x, steps * frame.cell.w - frame.eye.y, flat.y);
}

fn sample(at: vec2<i32>) -> f32 {
    let i = u32(at.y) * u32(frame.cell.z) + u32(at.x);
    return f32((heights[i / 2u] >> (16u * (i % 2u))) & 0xffffu);
}

@vertex
fn vs_grid(@builtin(vertex_index) vertex: u32, @location(0) patch_of: u32) -> Corner {
    let level = patch_of >> 24u;
    let in_patch = vec2(vertex % 9u, vertex / 9u);
    let block = vec2(patch_of & 0xfffu, (patch_of >> 12u) & 0xfffu);
    let at = vec2<i32>((block * 8u + in_patch) << vec2(level));
    let odd = vec2<i32>((in_patch % 2u) << vec2(level));
    let own = sample(at);
    let far = length(relative(at, vec2(0.0), own) + frame.lod.xyz) / (frame.lod.w * f32(1u << level));
    let change = clamp((far - frame.eye.w) / (1.0 - frame.eye.w), 0.0, 1.0);
    // At the end of the change the vertex is exactly its neighbour, so no edge can open.
    if change >= 1.0 {
        return corner(relative(at - odd, vec2(0.0), sample(at - odd)));
    }
    let steps = own + (sample(at - odd) - own) * change;
    return corner(relative(at, vec2<f32>(odd) * change, steps));
}

@vertex
fn vs_tile(@location(0) vertex: u32, @location(1) tile: u32) -> Corner {
    let at = vec2(tile & 0xffffu, tile >> 16u) + vec2(vertex & 0xffu, (vertex >> 8u) & 0xffu);
    return corner(relative(vec2<i32>(at), vec2(0.0), f32(vertex >> 16u)));
}

// The picture the times are read on: one light on the slope of the ground.
@fragment
fn fs_shade(in: Corner) -> @location(0) vec4<f32> {
    let normal = normalize(cross(dpdx(in.from_eye), dpdy(in.from_eye)));
    let light = abs(dot(normal, vec3(0.48, 0.8, 0.36)));
    return vec4(vec3(0.45, 0.5, 0.35) * (0.2 + 0.8 * light), 1.0);
}

// The picture the score is read on: metres from the camera times 2^19, in four bytes.
@fragment
fn fs_distance(in: Corner) -> @location(0) vec4<f32> {
    let far = u32(length(in.from_eye) * 524288.0);
    return vec4<f32>((vec4(far) >> vec4(24u, 16u, 8u, 0u)) & vec4(255u)) / 255.0;
}
