import atlas::lit_common;
// Cheap ambient occlusion (`ao.rs`): one full-screen pass over the depth prepass writes how much
// of the ambient light reaches each pixel (1 all of it); the lit shaders read it with
// `occluded_share`. Positions are camera-relative and come back from depth through the inverse of
// the view projection, so a perspective and a parallel view need no code of their own. The
// constants are given by `ao.rs`, their one home.

// How far a surface still darkens another, metres.
override OCCLUSION_RADIUS: f32;
// Depth samples per pixel.
override OCCLUSION_SAMPLES: u32;
// How strongly the mean of the samples darkens.
override OCCLUSION_STRENGTH: f32;
// The sine of the height over the surface below which a sample does not count.
override OCCLUSION_BIAS: f32;
// The radius is at most this part of the height of the view at the pixel's distance.
override OCCLUSION_SCREEN: f32;
// Where the radius covers fewer pixels than this there is no occlusion; it is whole at four times
// as many.
override OCCLUSION_PIXELS: f32;

// A triangle over the whole target.
@vertex
fn vs_occlusion(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let x = f32((index << 1u) & 2u);
    let y = f32(index & 2u);
    return vec4<f32>(2.0 * x - 1.0, 2.0 * y - 1.0, 0.0, 1.0);
}

// The reversed depth at `texel`: 0, as for the sky, outside the picture.
fn occlusion_depth(texel: vec2<i32>) -> f32 {
    let size = vec2<i32>(textureDimensions(contact_depth));
    if (texel.x < 0 || texel.y < 0 || texel.x >= size.x || texel.y >= size.y) {
        return 0.0;
    }
    return textureLoad(contact_depth, texel, 0);
}

// The camera-relative point seen at the centre of `texel` with the reversed `depth`.
fn occlusion_position(texel: vec2<i32>, depth: f32) -> vec3<f32> {
    let uv = (vec2<f32>(texel) + vec2<f32>(0.5)) / vec2<f32>(textureDimensions(contact_depth));
    let point = globals.inv_view_proj * vec4<f32>(2.0 * uv.x - 1.0, 1.0 - 2.0 * uv.y, depth, 1.0);
    return point.xyz / point.w;
}

// The surface's own step from `texel` to the next one `along`, taken on the side that lies on the
// same surface: depth is linear across the picture on a plane, in both kinds of view, so it is the
// side whose next two depths point at this one best. Zero with nothing on either side.
fn occlusion_edge(texel: vec2<i32>, depth: f32, along: vec2<i32>) -> vec3<f32> {
    let back = occlusion_depth(texel - along);
    let ahead = occlusion_depth(texel + along);
    let back_error = abs(2.0 * back - occlusion_depth(texel - 2 * along) - depth);
    let ahead_error = abs(2.0 * ahead - occlusion_depth(texel + 2 * along) - depth);
    let centre = occlusion_position(texel, depth);
    if (ahead > 0.0 && (back <= 0.0 || ahead_error <= back_error)) {
        return occlusion_position(texel + along, ahead) - centre;
    }
    if (back > 0.0) {
        return centre - occlusion_position(texel - along, back);
    }
    return vec3<f32>(0.0);
}

// The normal of the surface seen at `texel`, towards the eye.
fn occlusion_normal(texel: vec2<i32>, depth: f32) -> vec3<f32> {
    var to_eye = -occlusion_position(texel, depth);
    if (globals.grade.w > 0.5) {
        to_eye = -view_forward();
    }
    let across = occlusion_edge(texel, depth, vec2<i32>(1, 0));
    let down = occlusion_edge(texel, depth, vec2<i32>(0, 1));
    let normal = cross(across, down);
    let size = length(normal);
    if (size <= 0.0) {
        return normalize(to_eye);
    }
    return normal * (select(-1.0, 1.0, dot(normal, to_eye) >= 0.0) / size);
}

// The share of the ambient light that reaches the surface seen at `texel`: samples on a
// golden-angle spiral over the radius, each darkening by how high over the surface it stands and
// how near it is. The four pixels of a 2x2 block turn the spiral by a quarter step each, which the
// filter of `occluded_share` evens out.
fn occlusion_term(texel: vec2<i32>) -> f32 {
    let depth = occlusion_depth(texel);
    if (depth <= 0.0) {
        return 1.0;
    }
    let centre = occlusion_position(texel, depth);
    let clip = globals.view_proj * vec4<f32>(centre, 1.0);
    let height = clip.w * globals.contact_view.y;
    let radius = min(OCCLUSION_RADIUS, OCCLUSION_SCREEN * height);
    let reach = radius / height * f32(textureDimensions(contact_depth).y);
    if (reach <= OCCLUSION_PIXELS) {
        return 1.0;
    }
    let normal = occlusion_normal(texel, depth);
    let phase = 0.25 * f32((texel.x & 1) + 2 * (texel.y & 1));
    var sum = 0.0;
    for (var i = 0u; i < OCCLUSION_SAMPLES; i = i + 1u) {
        let turn = 2.39996323 * (f32(i) + phase);
        let share = (f32(i) + phase + 0.125) / f32(OCCLUSION_SAMPLES);
        let offset = vec2<f32>(cos(turn), sin(turn)) * (share * reach);
        let at = vec2<i32>(floor(vec2<f32>(texel) + vec2<f32>(0.5) + offset));
        let seen = occlusion_depth(at);
        // Its own pixel says nothing: a rounding error over no distance looked like a wall.
        if (seen <= 0.0 || all(at == texel)) {
            continue;
        }
        let to = occlusion_position(at, seen) - centre;
        let d2 = dot(to, to);
        let rise = dot(to, normal) / max(sqrt(d2), 1.0e-6) - OCCLUSION_BIAS;
        sum = sum + max(rise, 0.0) * max(1.0 - d2 / (radius * radius), 0.0);
    }
    let fade = min((reach - OCCLUSION_PIXELS) / (3.0 * OCCLUSION_PIXELS), 1.0);
    return clamp(1.0 - fade * OCCLUSION_STRENGTH * sum / f32(OCCLUSION_SAMPLES), 0.0, 1.0);
}

@fragment
fn fs_occlusion(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    return vec4<f32>(occlusion_term(vec2<i32>(at.xy)), 0.0, 0.0, 1.0);
}
