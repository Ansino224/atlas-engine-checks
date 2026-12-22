// The ground grid: a quad on the plane y = 0 around the camera, shaded as dark lines with a light
// edge that stay one pixel wide (fwidth), fade with distance and with a grazing view, and cross-fade between three
// powers of ten. Positions are camera-relative; `phase` brings them back to the grid's cells
// without losing precision far from the origin.

struct Globals {
    view_proj: mat4x4<f32>,
    light: vec4<f32>,
    grade: vec4<f32>,
};

struct Params {
    // Height of the plane relative to the camera, finest step, weight of the finest level,
    // weight of the coarsest level.
    a: vec4<f32>,
    // Fade distance, half side of the quad, alpha of the axis lines, alpha of the grid lines.
    b: vec4<f32>,
    // Phase in x and z (the camera position reduced to the coarsest cell), then the camera-
    // relative position of the z axis (x = 0) and of the x axis (z = 0).
    c: vec4<f32>,
    line: vec4<f32>,
    // w: how steeply the view looks at the plane, 0 to 1 (read in a parallel view).
    x_axis: vec4<f32>,
    z_axis: vec4<f32>,
    // The light edge of a line and its alpha.
    edge: vec4<f32>,
    // Camera-relative x and z of the focus, its radius (0: none) and the share left far from it.
    focus: vec4<f32>,
};

@group(0) @binding(0) var<uniform> globals: Globals;
@group(0) @binding(1) var<uniform> grid: Params;

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) rel: vec3<f32>,
};

@vertex
fn vs(@builtin(vertex_index) index: u32) -> VertexOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, 1.0), vec2<f32>(-1.0, 1.0),
    );
    let corner = corners[index] * grid.b.y;
    var out: VertexOut;
    out.rel = vec3<f32>(corner.x, grid.a.x, corner.y);
    out.clip = globals.view_proj * vec4<f32>(out.rel, 1.0);
    // A hair towards the eye (reversed depth: larger), so a floor whose top is the grid's plane
    // does not fight it for depth.
    if (globals.grade.w > 0.5) {
        out.clip.z = out.clip.z + PARALLEL_LIFT;
    } else {
        out.clip.z = out.clip.z * LIFT;
    }
    return out;
}

// How much nearer the grid is drawn than its plane: a ten-thousandth of the distance, and in a
// parallel view this part of its depth.
const LIFT: f32 = 1.0002;
const PARALLEL_LIFT: f32 = 1.0e-5;
// How many radii from the focus the lines are faintest.
const AWAY_AT: f32 = 4.0;

// Coverage of the lines of one level. x: the line, 1 on it and 0 a pixel away; y: the light edge
// along one side of it, a pixel farther, so the line reads on a dark floor and on a light one.
// Both are gone before the cells are too few pixels wide to hold them.
fn level(coord: vec2<f32>) -> vec2<f32> {
    let width = max(fwidth(coord), vec2<f32>(1.0e-6));
    let offset = (fract(coord + 0.5) - 0.5) / width;
    let cover = vec2<f32>(1.0) - min(abs(offset), vec2<f32>(1.0));
    let edge = vec2<f32>(1.0) - min(abs(offset - vec2<f32>(1.0)), vec2<f32>(1.0));
    let fade = 1.0 - smoothstep(0.12, 0.35, max(width.x, width.y));
    return vec2<f32>(max(cover.x, cover.y), max(edge.x, edge.y)) * fade;
}

// Coverage of an axis line 1.5 pixels wide at `offset` from the fragment.
fn axis(offset: f32, per_pixel: f32) -> f32 {
    return 1.0 - clamp(abs(offset) / max(per_pixel, 1.0e-6) - 0.5, 0.0, 1.0);
}

@fragment
fn fs(in: VertexOut) -> @location(0) vec4<f32> {
    let p = in.rel.xz;
    let q = p + grid.c.xy;
    let step = grid.a.y;
    let lines = max(
        max(level(q / step) * grid.a.z, level(q / (step * 10.0))),
        level(q / (step * 100.0)) * grid.a.w,
    );
    // Strongest round the focus.
    let off = distance(p, grid.focus.xy);
    let away = smoothstep(grid.focus.z, grid.focus.z * AWAY_AT + 1.0e-6, off);
    let near = mix(1.0, grid.focus.w, away);
    // The dark line over its light edge.
    let core = lines.x * grid.b.w * near;
    let edge = lines.y * grid.edge.w * near * (1.0 - core);
    var alpha = core + edge;
    var rgb = (grid.line.rgb * core + grid.edge.rgb * edge) / max(alpha, 1.0e-6);
    // The axes: x = 0 is the z axis (blue), z = 0 is the x axis (red).
    let z_cover = axis(p.x - grid.c.z, fwidth(p.x)) * grid.b.z;
    let x_cover = axis(p.y - grid.c.w, fwidth(p.y)) * grid.b.z;
    for (var i = 0; i < 2; i = i + 1) {
        let cover = select(x_cover, z_cover, i == 0);
        let tint = select(grid.x_axis.rgb, grid.z_axis.rgb, i == 0);
        let merged = cover + alpha * (1.0 - cover);
        rgb = (tint * cover + rgb * alpha * (1.0 - cover)) / max(merged, 1.0e-6);
        alpha = merged;
    }
    let away_from_eye = length(in.rel);
    let fade_far = 1.0 - smoothstep(0.3 * grid.b.x, grid.b.x, away_from_eye);
    // How steeply the view meets the plane: one angle in a parallel view.
    var steep = abs(in.rel.y) / max(away_from_eye, 1.0e-6);
    if (globals.grade.w > 0.5) {
        steep = grid.x_axis.w;
    }
    let fade_angle = smoothstep(0.03, 0.3, steep);
    return vec4<f32>(rgb, alpha * fade_far * fade_angle);
}
