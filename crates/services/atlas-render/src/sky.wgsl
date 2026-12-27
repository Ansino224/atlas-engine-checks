import atlas::lit_common;
// The sky: one triangle over the whole target, drawn first in the scene pass without depth,
// coloured by the view ray. Above the horizon the gradient of `lighting::sky_color` with the sun's
// halo and disc; below it the lit ground (`SceneLighting::lit_ground`) as a level plane at height
// 0, in the fog at its distance and in the haze of the horizon (`lighting::ground_haze`). Then
// exposed and tone mapped like the lit surfaces (so the fog meets the horizon exactly). It imports
// `shader.wgsl` (`atlas::lit_common`), whose globals and tone curves it uses.

// How much brighter than its light on a surface the sun's disc is drawn.
const DISC: f32 = 20.0;

struct SkyOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

@vertex
fn vs_sky(@builtin(vertex_index) index: u32) -> SkyOut {
    var corners = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(3.0, -1.0), vec2<f32>(-1.0, 3.0),
    );
    var out: SkyOut;
    out.ndc = corners[index];
    out.clip = vec4<f32>(out.ndc, 0.5, 1.0);
    return out;
}

@fragment
fn fs_sky(in: SkyOut) -> @location(0) vec4<f32> {
    // Depth 1 is the near plane under reverse-Z: a point on it lies on the view ray. In a
    // parallel view every ray has one direction.
    let near = globals.inv_view_proj * vec4<f32>(in.ndc, 1.0, 1.0);
    var ray = near.xyz / near.w;
    if (globals.grade.w > 0.5) {
        ray = view_forward();
    }
    let dir = normalize(ray);
    // The distance to the sun's middle along the chord, and its change across a pixel.
    let off = length(dir + globals.light.xyz);
    let pixel = max(fwidth(off), 1.0e-6);
    var sky = globals.horizon.rgb;
    if (dir.y >= 0.0) {
        sky = sky_color(dir.y);
        if (globals.sky_sun.x > 0.0) {
            let disc = 1.0 - smoothstep(globals.sky_sun.x - pixel, globals.sky_sun.x + pixel, off);
            sky = sky + globals.sun.rgb * (DISC * disc);
        }
        sky = sky + sun_halo(dir);
    } else {
        let distance = globals.sky_ground.w / max(-dir.y, 1.0e-6);
        var haze = exp(dir.y * globals.sky_sun.z);
        if (globals.horizon.w > globals.zenith.w) {
            haze = air_cover(dir.y, distance);
        }
        sky = mix(globals.sky_ground.rgb, globals.horizon.rgb + sun_halo(dir), haze);
    }
    return vec4<f32>(tone_map(sky * globals.grade.x, globals.grade.y), 1.0);
}
