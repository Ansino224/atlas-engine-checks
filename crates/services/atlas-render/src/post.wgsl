import atlas::lit_common;

// The post chain (`post.rs`, anti-aliasing-and-upscaling sections 5 and 7): full-screen passes
// after the scene. Imports `shader.wgsl` (`atlas::lit_common`) for its tone curves; its own bindings (20 to 22) do
// not meet the lit ones.
// - `fs_tonemap`: exposure and the tone curve over the resolved linear scene (the inline grade
//   of the lit shader, run once per pixel after the multisample resolve).
// - `fs_fxaa`: an FXAA-class filter written from the published description of the algorithm
//   (Lottes 2009/2011): luma contrast test, edge direction from second differences, a walk
//   along the edge to its ends, a blend across it, and a sub-pixel term.
// - `fs_sharpen`: a contrast-adaptive sharpener in the manner of AMD's published CAS
//   description: a negative cross lobe scaled down where the neighbourhood is near black or
//   white, so flat areas and strong edges do not ring.
// - `fs_scale`: a bilinear copy from the render size to the display size.

struct Post {
    // x: exposure scale (2^ev); y: tone curve; zw: one source texel in texture coordinates.
    grade: vec4<f32>,
    // x: sharpening strength (0 to 1); y: 1 when the source has the size of the output.
    params: vec4<f32>,
};
@group(0) @binding(20) var<uniform> post: Post;
@group(0) @binding(21) var post_source: texture_2d<f32>;
@group(0) @binding(22) var post_sampler: sampler;

struct FullOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

// One triangle that covers the screen; `uv` runs from the top left.
@vertex
fn vs_full(@builtin(vertex_index) i: u32) -> FullOut {
    var corners = array<vec2<f32>, 3>(vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0));
    let p = corners[i];
    var out: FullOut;
    out.clip = vec4<f32>(p, 0.0, 1.0);
    out.uv = vec2<f32>(0.5 * p.x + 0.5, 0.5 - 0.5 * p.y);
    return out;
}

@fragment
fn fs_tonemap(in: FullOut) -> @location(0) vec4<f32> {
    let c = textureLoad(post_source, vec2<i32>(in.clip.xy), 0);
    return vec4<f32>(tone_map(c.rgb * post.grade.x, post.grade.y), c.a);
}

// The source at the pixel's centre: the texel itself when the sizes match (exact), else a
// bilinear sample.
fn post_centre(in: FullOut) -> vec4<f32> {
    if (post.params.y > 0.5) {
        return textureLoad(post_source, vec2<i32>(in.clip.xy), 0);
    }
    return textureSampleLevel(post_source, post_sampler, in.uv, 0.0);
}

fn post_at(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(post_source, post_sampler, uv, 0.0);
}

// Perceived brightness of a colour, square-rooted so dark edges count as much as bright ones.
fn post_luma(c: vec3<f32>) -> f32 {
    return sqrt(max(dot(c, vec3<f32>(0.299, 0.587, 0.114)), 0.0));
}

fn post_luma_at(uv: vec2<f32>) -> f32 {
    return post_luma(post_at(uv).rgb);
}

// The steps of the walk along an edge, in texels: fine first, then longer.
const FXAA_STEPS = array<f32, 10>(1.0, 1.0, 1.0, 1.0, 1.5, 2.0, 2.0, 2.0, 4.0, 8.0);

@fragment
fn fs_fxaa(in: FullOut) -> @location(0) vec4<f32> {
    let texel = post.grade.zw;
    let uv = in.uv;
    let centre = post_centre(in);
    let m = post_luma(centre.rgb);
    let n = post_luma_at(uv + vec2<f32>(0.0, -texel.y));
    let s = post_luma_at(uv + vec2<f32>(0.0, texel.y));
    let e = post_luma_at(uv + vec2<f32>(texel.x, 0.0));
    let w = post_luma_at(uv + vec2<f32>(-texel.x, 0.0));
    let lo = min(m, min(min(n, s), min(e, w)));
    let hi = max(m, max(max(n, s), max(e, w)));
    let range = hi - lo;
    // Too little contrast: a flat area, left exactly as it is.
    if (range < max(0.0312, hi * 0.125)) {
        return centre;
    }
    let nw = post_luma_at(uv + vec2<f32>(-texel.x, -texel.y));
    let ne = post_luma_at(uv + vec2<f32>(texel.x, -texel.y));
    let sw = post_luma_at(uv + vec2<f32>(-texel.x, texel.y));
    let se = post_luma_at(uv + vec2<f32>(texel.x, texel.y));
    // The edge runs along the direction with the smaller second difference.
    let edge_h = abs(nw + ne - 2.0 * n) + 2.0 * abs(w + e - 2.0 * m) + abs(sw + se - 2.0 * s);
    let edge_v = abs(nw + sw - 2.0 * w) + 2.0 * abs(n + s - 2.0 * m) + abs(ne + se - 2.0 * e);
    let horizontal = edge_h >= edge_v;
    let before = select(w, n, horizontal);
    let after = select(e, s, horizontal);
    let g_before = abs(before - m);
    let g_after = abs(after - m);
    var across = select(texel.x, texel.y, horizontal);
    var other = after;
    if (g_before >= g_after) {
        across = -across;
        other = before;
    }
    let gradient = 0.25 * max(g_before, g_after);
    let middle = 0.5 * (m + other);
    // Half a texel across, on the edge itself; then walk both ways along it.
    let along = select(vec2<f32>(0.0, texel.y), vec2<f32>(texel.x, 0.0), horizontal);
    var start = uv;
    if (horizontal) {
        start.y = start.y + 0.5 * across;
    } else {
        start.x = start.x + 0.5 * across;
    }
    var p1 = start - along;
    var p2 = start + along;
    var d1 = post_luma_at(p1) - middle;
    var d2 = post_luma_at(p2) - middle;
    var done1 = abs(d1) >= gradient;
    var done2 = abs(d2) >= gradient;
    var steps = FXAA_STEPS;
    for (var i = 1; i < 10; i = i + 1) {
        if (done1 && done2) {
            break;
        }
        if (!done1) {
            p1 = p1 - along * steps[i];
            d1 = post_luma_at(p1) - middle;
            done1 = abs(d1) >= gradient;
        }
        if (!done2) {
            p2 = p2 + along * steps[i];
            d2 = post_luma_at(p2) - middle;
            done2 = abs(d2) >= gradient;
        }
    }
    let dist1 = select(uv.y - p1.y, uv.x - p1.x, horizontal);
    let dist2 = select(p2.y - uv.y, p2.x - uv.x, horizontal);
    let first_nearer = dist1 < dist2;
    let span = max(dist1 + dist2, 1.0e-6);
    // Blend only when the nearer end is where the edge really changes side.
    let centre_below = m < middle;
    let ends_right = select((d2 < 0.0) != centre_below, (d1 < 0.0) != centre_below, first_nearer);
    var offset = select(0.0, 0.5 - min(dist1, dist2) / span, ends_right);
    // Sub-pixel aliasing: how far the centre is from the mean of its neighbourhood.
    let mean = (2.0 * (n + s + e + w) + (nw + ne + sw + se)) / 12.0;
    let sub = clamp(abs(mean - m) / range, 0.0, 1.0);
    let smooth_sub = (-2.0 * sub + 3.0) * sub * sub;
    offset = max(offset, smooth_sub * smooth_sub * 0.75);
    var at = uv;
    if (horizontal) {
        at.y = at.y + offset * across;
    } else {
        at.x = at.x + offset * across;
    }
    return vec4<f32>(post_at(at).rgb, centre.a);
}

@fragment
fn fs_sharpen(in: FullOut) -> @location(0) vec4<f32> {
    let texel = post.grade.zw;
    let uv = in.uv;
    let centre = post_centre(in);
    let c = centre.rgb;
    let n = post_at(uv + vec2<f32>(0.0, -texel.y)).rgb;
    let s = post_at(uv + vec2<f32>(0.0, texel.y)).rgb;
    let e = post_at(uv + vec2<f32>(texel.x, 0.0)).rgb;
    let w = post_at(uv + vec2<f32>(-texel.x, 0.0)).rgb;
    let lo = min(c, min(min(n, s), min(e, w)));
    let hi = max(c, max(max(n, s), max(e, w)));
    // Less sharpening where there is little room before black or white.
    let room = clamp(min(lo, vec3<f32>(1.0) - hi) / max(hi, vec3<f32>(1.0e-4)), vec3<f32>(0.0), vec3<f32>(1.0));
    let lobe = -sqrt(room) * (0.2 * clamp(post.params.x, 0.0, 1.0));
    let sharpened = (c + (n + s + e + w) * lobe) / (vec3<f32>(1.0) + 4.0 * lobe);
    return vec4<f32>(clamp(sharpened, vec3<f32>(0.0), vec3<f32>(1.0)), centre.a);
}

@fragment
fn fs_scale(in: FullOut) -> @location(0) vec4<f32> {
    return post_at(in.uv);
}
