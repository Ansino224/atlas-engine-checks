// Lit instanced meshes: the texture (white when an item has none) times the item colour, Lambert
// plus a constant ambient term, then exposure and a tone curve. With the scene lighting on
// (`grade.z`), the ambient is the light of the whole sky gradient and of the ground, the sun has a
// colour, and distance fog blends towards the horizon colour with the sun's halo (see `lighting.rs`); off, the code
// path is the one from before scene lighting, so the default draws bit for bit as it did.
// World positions are camera-relative. Normals go through the normal matrix (|det| times the
// inverse transpose of the model's 3x3 part, so non-uniform scale lights correctly); a face
// seen from behind (double-sided meshes) is lit with its normal flipped. The w of the first
// normal-matrix column is the sign of the model determinant: a mirrored instance reaches the
// screen with its winding reversed, so `front_facing` is reversed too.
// Point and spot lights (`lights.rs`) add to either path when there are any; with none, the
// code above runs unchanged. The w of the second normal-matrix column is the alpha cutoff of a
// masked mesh: a fragment whose alpha is below it is discarded (0 cuts nothing).
// The sun's shadow (`shadow.rs`) darkens the sun's term when `shadow.x` is on; off, the sun's
// term is the one from before shadows. Its contact shadows (`contact.rs`) darken it further when
// `contact.x` is on too; off, the term is the one from before them. The ambient occlusion
// (`ao.rs`) darkens the ambient term when `sky_sun.w` is on; off, the term is the one from before it. The standard PBR material's entry points (`pbr.wgsl`) are
// appended to this file and share its globals and helpers.

struct Globals {
    view_proj: mat4x4<f32>,
    // xyz: direction the light travels; w: ambient.
    light: vec4<f32>,
    // x: exposure scale (2^ev); y: tone curve (0 none, 1 Reinhard, 2 ACES fit, 3 Khronos PBR
    // Neutral, 4 AgX, 5 AgX Punchy); z: 1 when the scene lighting below is on; w: 1 when the
    // view is parallel (orthographic).
    grade: vec4<f32>,
    // The scene lighting. rgb: zenith, horizon, the ambient from below, sun colour times
    // intensity; w of the zenith: fog start; w of the horizon: fog end; w of the ambient from
    // below: the haze's share (`lighting::haze_share`); w of the sun: how much the ambient leans to
    // its side (`lighting::shape_strength`).
    zenith: vec4<f32>,
    horizon: vec4<f32>,
    ground: vec4<f32>,
    sun: vec4<f32>,
    // Clip space to camera-relative world (the sky's view rays).
    inv_view_proj: mat4x4<f32>,
    // x: the number of point and spot lights.
    light_count: vec4<f32>,
    lights: array<LocalLight, 8>,
    // Camera-relative world to the shadow clip space of each cascade's tile.
    shadow_view_proj: array<mat4x4<f32>, 4>,
    // x: 0 no shadow, 1 the 3x3 filter, 2 one tap, 3 the 16-tap disk; y: the cascade count;
    // z: filter tap spacing in atlas coordinates.
    shadow: vec4<f32>,
    // Per cascade: the depth bias; the normal offset, metres; the far bound and the start (view
    // distances).
    shadow_bias: vec4<f32>,
    shadow_offset: vec4<f32>,
    shadow_far: vec4<f32>,
    shadow_near: vec4<f32>,
    // xyz: the camera's forward axis.
    shadow_forward: vec4<f32>,
    // The sun's contact shadows (`contact.rs`). x: 1 on, 0 off; y: steps; z: length, metres;
    // w: thickness, metres.
    contact: vec4<f32>,
    // x: the camera's near plane; y: the height of the view one metre ahead; z: the far plane of
    // a parallel view; w: 1 when the view is one.
    contact_view: vec4<f32>,
    // The sky (`lighting::sky_floats`). rgb: the lit ground below the horizon; w: the height of the
    // eye over it.
    sky_ground: vec4<f32>,
    // x: the chord from the middle of the sun's disc to its edge, 0 without one; y: the strength
    // of its halo; z: the rate of the horizon's haze; w: 1 with the ambient occlusion (`ao.rs`).
    sky_sun: vec4<f32>,
};

// One point or spot light, as `lights::light_floats` writes it.
struct LocalLight {
    // xyz: camera-relative position; w: range.
    position: vec4<f32>,
    // rgb: colour times intensity in shader units; w: 1 for a spot.
    color: vec4<f32>,
    // xyz: the unit axis of a spot; w: the cosine of its outer angle.
    axis: vec4<f32>,
    // x: the cosine of the inner angle.
    cone: vec4<f32>,
};
@group(0) @binding(0) var<uniform> globals: Globals;
@group(0) @binding(1) var albedo_texture: texture_2d<f32>;
@group(0) @binding(2) var albedo_sampler: sampler;
@group(0) @binding(3) var shadow_map: texture_depth_2d;
@group(0) @binding(4) var shadow_sampler: sampler_comparison;
// The depth prepass of the contact shadows and the ambient occlusion (one texel while they are
// off).
@group(0) @binding(14) var contact_depth: texture_depth_2d;
// The ambient occlusion's term in its red channel (not read while it is off).
@group(0) @binding(30) var occlusion_map: texture_2d<f32>;

// Where the anchor of each block of still instances is from the camera (`instance_blocks.rs`);
// the first is zero, that of the instances whose matrix is relative to the camera.
@group(0) @binding(31) var<storage, read> block_offsets: array<vec4<f32>>;

// The matrix of an instance relative to the camera; `block` is the w of its third normal-matrix
// column.
fn placed(model: mat4x4<f32>, block: f32) -> mat4x4<f32> {
    let offset = block_offsets[u32(block)].xyz;
    return mat4x4<f32>(model[0], model[1], model[2], vec4<f32>(model[3].xyz + offset, model[3].w));
}

struct VertexIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) model0: vec4<f32>,
    @location(3) model1: vec4<f32>,
    @location(4) model2: vec4<f32>,
    @location(5) model3: vec4<f32>,
    @location(6) color: vec4<f32>,
    @location(7) uv: vec2<f32>,
    @location(8) normal0: vec4<f32>,
    @location(9) normal1: vec4<f32>,
    @location(10) normal2: vec4<f32>,
};

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) color: vec4<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) @interpolate(flat) mirror: f32,
    // Camera-relative position, for the fog distance and the local lights.
    @location(4) rel: vec3<f32>,
    @location(5) @interpolate(flat) cutoff: f32,
};

@vertex
fn vs(in: VertexIn) -> VertexOut {
    let model = placed(mat4x4<f32>(in.model0, in.model1, in.model2, in.model3), in.normal2.w);
    var out: VertexOut;
    let world = model * vec4<f32>(in.position, 1.0);
    out.clip = globals.view_proj * world;
    out.normal = mat3x3<f32>(in.normal0.xyz, in.normal1.xyz, in.normal2.xyz) * in.normal;
    out.mirror = in.normal0.w;
    out.color = in.color;
    out.uv = in.uv;
    out.rel = world.xyz;
    out.cutoff = in.normal1.w;
    return out;
}

// Khronos PBR Neutral, as `tonemap::neutral` on the CPU.
fn neutral(color: vec3<f32>) -> vec3<f32> {
    let start = 0.8 - 0.04;
    let x = min(color.r, min(color.g, color.b));
    let offset = select(0.04, x - x * x / 0.16, x < 0.08);
    let c = color - vec3<f32>(offset);
    let peak = max(c.r, max(c.g, c.b));
    if (peak < start) {
        return c;
    }
    let d = 1.0 - start;
    let new_peak = 1.0 - d * d / (peak + d - start);
    let g = 1.0 - 1.0 / (0.15 * (peak - new_peak) + 1.0);
    let scaled = c * (new_peak / peak);
    return scaled + (vec3<f32>(new_peak) - scaled) * g;
}

// AgX in Wrensch's polynomial fit, as `tonemap::agx` on the CPU; `punchy` adds the look of
// `tonemap::agx_punchy`, and `lift` the white of `tonemap::agx_lifted`.
fn agx(color: vec3<f32>, punchy: bool, lift: f32) -> vec3<f32> {
    let inset = mat3x3<f32>(
        vec3<f32>(0.842479062253094, 0.0423282422610123, 0.0423756549057051),
        vec3<f32>(0.0784335999999992, 0.878468636469772, 0.0784336),
        vec3<f32>(0.0792237451477643, 0.0791661274605434, 0.879142973793104),
    );
    let outset = mat3x3<f32>(
        vec3<f32>(1.19687900512017, -0.0528968517574562, -0.0529716355144438),
        vec3<f32>(-0.0980208811401368, 1.15190312990417, -0.0980434501171241),
        vec3<f32>(-0.0990297440797205, -0.0989611768448433, 1.15107367264116),
    );
    let min_ev = -12.47393;
    let max_ev = 4.026069;
    let ev = clamp(log2(max(inset * color, vec3<f32>(1.0e-10))), vec3<f32>(min_ev), vec3<f32>(max_ev));
    let x = (ev - vec3<f32>(min_ev)) / (max_ev - min_ev);
    let x2 = x * x;
    let x4 = x2 * x2;
    var curve = 15.5 * x4 * x2 - 40.14 * x4 * x + 31.96 * x4 - 6.868 * x2 * x + 0.4298 * x2
        + 0.1191 * x - vec3<f32>(0.00232);
    if (punchy) {
        let v = pow(max(curve, vec3<f32>(0.0)), vec3<f32>(1.35));
        let luma = dot(v, vec3<f32>(0.2126, 0.7152, 0.0722));
        curve = vec3<f32>(luma) + 1.4 * (v - vec3<f32>(luma));
        if (lift > 0.0) {
            let m = max(curve.r, max(curve.g, curve.b));
            let raised = m + (1.0 - m) * (lift * smoothstep(0.55, 0.85, m));
            curve = curve * (raised / max(m, 1.0e-6));
        }
    }
    return min(pow(max(outset * curve, vec3<f32>(0.0)), vec3<f32>(2.2)), vec3<f32>(1.0));
}

// The same formulas as `tonemap::tone_map` on the CPU, in the same order of operations. The
// fraction of curve 5 is the lift of its white (`Grade::shader_curve`).
fn tone_map(c: vec3<f32>, curve: f32) -> vec3<f32> {
    if (curve < 0.5) {
        return c;
    }
    if (curve < 1.5) {
        return c / (vec3<f32>(1.0) + c);
    }
    if (curve > 3.5) {
        return agx(c, curve > 4.5, curve - 5.0);
    }
    if (curve > 2.5) {
        return neutral(c);
    }
    let numerator = c * (2.51 * c + vec3<f32>(0.03));
    let denominator = c * (2.43 * c + vec3<f32>(0.59)) + vec3<f32>(0.14);
    return clamp(numerator / denominator, vec3<f32>(0.0), vec3<f32>(1.0));
}

// `lighting::fog_factor` on the CPU.
fn fog_factor(distance: f32, start: f32, end: f32) -> f32 {
    if (end <= start) {
        return 0.0;
    }
    return clamp((distance - start) / (end - start), 0.0, 1.0);
}

// `lighting::sky_color` on the CPU over the lit ground: what a surface mirrors.
fn sky_color(up: f32) -> vec3<f32> {
    if (up >= 0.0) {
        return mix(globals.horizon.rgb, globals.zenith.rgb, up * (2.0 - up));
    }
    return mix(globals.horizon.rgb, globals.sky_ground.rgb, min(-up * 4.0, 1.0));
}

// `SceneLighting::halo` on the CPU: the sun's glow in the direction `dir`.
fn sun_halo(dir: vec3<f32>) -> vec3<f32> {
    if (globals.sky_sun.y <= 0.0) {
        return vec3<f32>(0.0);
    }
    let c = dot(dir, -globals.light.xyz) - 1.0;
    return globals.sun.rgb * (globals.sky_sun.y * (0.7 * exp(28.0 * c) + 0.3 * exp(4.0 * c)));
}

// The colour of the haze and of the fog in the direction of `rel`: the horizon's, with the sun's
// glow.
fn air_color(rel: vec3<f32>) -> vec3<f32> {
    return globals.horizon.rgb + sun_halo(normalize(rel));
}

// `lighting::air_cover` on the CPU.
fn air_cover(up: f32, distance: f32) -> f32 {
    let fog = fog_factor(distance, globals.zenith.w, globals.horizon.w);
    return fog + (1.0 - fog) * min(8.0 * fog, 1.0) * exp(-abs(up) * globals.sky_sun.z);
}

// `surface` in the fog and the horizon's haze at the camera-relative `rel`.
fn fogged(surface: vec3<f32>, rel: vec3<f32>) -> vec3<f32> {
    let distance = length(rel);
    if (globals.horizon.w <= globals.zenith.w || distance <= globals.zenith.w) {
        return surface;
    }
    return mix(surface, air_color(rel), air_cover(rel.y / distance, distance));
}

// `lighting::hemisphere` on the CPU: the light of the whole sky gradient and of the ground on the
// normal `n`, and the sun's light scattered by the haze, brighter on the sun's side.
fn ambient_light(n: vec3<f32>) -> vec3<f32> {
    let up = n.y;
    let p2 = 1.5 * up * up - 0.5;
    let zenith = 0.33333334 + 0.41666666 * up + 0.07291666 * p2;
    let ground = 0.4375 - 0.48958334 * up + 0.0378418 * p2;
    let horizon = 1.0 - zenith - ground;
    let haze = globals.ground.w * (0.5 + 0.5 * up);
    let shape = 1.0 - globals.sun.w * dot(n.xz, globals.light.xz);
    return (globals.zenith.rgb * zenith + globals.horizon.rgb * horizon
        + globals.ground.rgb * ground + globals.sun.rgb * haze) * shape;
}

// The direction the view looks in: the same everywhere in a parallel view.
fn view_forward() -> vec3<f32> {
    let near = globals.inv_view_proj * vec4<f32>(0.0, 0.0, 1.0, 1.0);
    let far = globals.inv_view_proj * vec4<f32>(0.0, 0.0, 0.0, 1.0);
    return normalize(far.xyz - near.xyz);
}

// `lights::range_window` on the CPU.
fn range_window(distance: f32, range: f32) -> f32 {
    let r = distance / range;
    let r2 = r * r;
    let w = clamp(1.0 - r2 * r2, 0.0, 1.0);
    return w * w;
}

// `lights::spot_cone` on the CPU.
fn spot_cone(cos_angle: f32, cos_inner: f32, cos_outer: f32) -> f32 {
    let t = clamp((cos_angle - cos_outer) / max(cos_inner - cos_outer, 1.0e-4), 0.0, 1.0);
    return t * t;
}

// The light of every point and spot light at the camera-relative `rel` facing `n`, as
// `lights::irradiance` on the CPU.
fn local_lights(rel: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    let count = u32(globals.light_count.x);
    for (var i = 0u; i < min(count, 8u); i = i + 1u) {
        let light = globals.lights[i];
        let to = light.position.xyz - rel;
        let d2 = dot(to, to);
        let d = sqrt(d2);
        let l = to / max(d, 1.0e-6);
        let attenuation = range_window(d, light.position.w) / max(d2, 1.0e-4);
        var cone = 1.0;
        if (light.color.w > 0.5) {
            cone = spot_cone(dot(-l, light.axis.xyz), light.cone.x, light.axis.w);
        }
        let facing = max(dot(n, l), 0.0);
        sum = sum + light.color.rgb * (attenuation * cone * facing);
    }
    return sum;
}

// The nine taps of the 3x3 filter, column by column (`aa::ShadowFilter::Pcf3x3`).
const SHADOW_GRID = array<vec2<f32>, 9>(
    vec2<f32>(-1.0, -1.0), vec2<f32>(-1.0, 0.0), vec2<f32>(-1.0, 1.0),
    vec2<f32>(0.0, -1.0), vec2<f32>(0.0, 0.0), vec2<f32>(0.0, 1.0),
    vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0),
);

// The 16 taps of the disk filter: a golden-angle spiral of radius 1.5 tap spacings
// (`aa::ShadowFilter::Disk16`).
const SHADOW_DISK = array<vec2<f32>, 16>(
    vec2<f32>(0.2652, 0.0000), vec2<f32>(-0.3387, 0.3102), vec2<f32>(0.0518, -0.5907),
    vec2<f32>(0.4269, 0.5568), vec2<f32>(-0.7833, -0.1386), vec2<f32>(0.7420, -0.4720),
    vec2<f32>(-0.2482, 0.9233), vec2<f32>(-0.4733, -0.9114), vec2<f32>(1.0270, 0.3750),
    vec2<f32>(-1.0684, 0.4410), vec2<f32>(0.5150, -1.1006), vec2<f32>(0.3806, 1.2134),
    vec2<f32>(-1.1471, -0.6648), vec2<f32>(1.3457, -0.2958), vec2<f32>(-0.8213, 1.1682),
    vec2<f32>(-0.1897, -1.4641),
);

// How much of the sun reaches the camera-relative `rel` with geometric normal `n` in cascade
// `c`: 1 lit, 0 in shadow, the mean of the filter's comparisons (each a 2x2 filtered one)
// between: 3x3 taps, one, or the 16 of the disk (`shadow.x`). With one cascade the map is the
// whole texture; with more each is a tile of the 2x2 atlas, row by row, and the taps stay
// inside it. `shadow::fit_cascades` on the CPU makes the matrices.
fn cascade_shadow(c: u32, rel: vec3<f32>, n: vec3<f32>) -> f32 {
    let p = rel + n * globals.shadow_offset[c];
    let clip = globals.shadow_view_proj[c] * vec4<f32>(p, 1.0);
    let local = vec2<f32>(0.5 + 0.5 * clip.x, 0.5 - 0.5 * clip.y);
    let outside = local.x < 0.0 || local.y < 0.0 || local.x > 1.0 || local.y > 1.0;
    if (outside || clip.z > 1.0 || clip.z < 0.0) {
        return 1.0;
    }
    let reference = clip.z + globals.shadow_bias[c];
    var uv = local;
    var lo = vec2<f32>(-1.0);
    var hi = vec2<f32>(2.0);
    if (globals.shadow.y > 1.5) {
        let origin = vec2<f32>(f32(c % 2u), f32(c / 2u)) * 0.5;
        let half_texel = vec2<f32>(0.5) / vec2<f32>(textureDimensions(shadow_map));
        uv = origin + local * 0.5;
        lo = origin + half_texel;
        hi = origin + vec2<f32>(0.5) - half_texel;
    }
    if (globals.shadow.x > 2.5) {
        var taps = SHADOW_DISK;
        var disk = 0.0;
        for (var k = 0; k < 16; k = k + 1) {
            let at = clamp(uv + taps[k] * globals.shadow.z, lo, hi);
            disk = disk + textureSampleCompareLevel(shadow_map, shadow_sampler, at, reference);
        }
        return disk / 16.0;
    }
    if (globals.shadow.x > 1.5) {
        return textureSampleCompareLevel(shadow_map, shadow_sampler, uv, reference);
    }
    // One loop over the nine offsets, in the order of the nested loops it replaced (the same
    // sums, bit for bit; the software adapter ran the nested loops about twice as slowly).
    var grid = SHADOW_GRID;
    var sum = 0.0;
    for (var k = 0; k < 9; k = k + 1) {
        let at = clamp(uv + grid[k] * globals.shadow.z, lo, hi);
        sum = sum + textureSampleCompareLevel(shadow_map, shadow_sampler, at, reference);
    }
    return sum / 9.0;
}

// The sun's shadow at the camera-relative `rel` with geometric normal `n`: one cascade is S0;
// with more, the first cascade whose far bound holds the view distance, blended linearly into
// the next across the part where the next one starts before it ends.
fn sun_shadow(rel: vec3<f32>, n: vec3<f32>) -> f32 {
    let count = u32(globals.shadow.y + 0.5);
    if (count <= 1u) {
        return cascade_shadow(0u, rel, n);
    }
    let d = dot(rel, globals.shadow_forward.xyz);
    var c = 0u;
    while (c + 1u < count && d > globals.shadow_far[c]) {
        c = c + 1u;
    }
    let lit = cascade_shadow(c, rel, n);
    // Held inside the four: the software adapter reads the next cascade's values for the pixels of
    // the last one too, whose index is past the end (L-test-12).
    let next = min(c + 1u, 3u);
    if (c + 1u < count) {
        let start = globals.shadow_near[next];
        let end = globals.shadow_far[c];
        if (d > start && end > start) {
            let t = (d - start) / (end - start);
            return mix(lit, cascade_shadow(next, rel, n), t);
        }
    }
    return lit;
}

// `contact::linear_depth` and, for a parallel view, `contact::ortho_depth` on the CPU: the view
// distance of a reversed depth.
fn linear_depth(depth: f32, near: f32) -> f32 {
    if (globals.contact_view.w > 0.5) {
        return near + (1.0 - depth) * (globals.contact_view.z - near);
    }
    if (depth <= 0.0) {
        return 3.40282347e38;
    }
    return near / depth;
}

// How much of the sun the contact ray lets through at the camera-relative `rel` with
// geometric normal `n`: 1 unless a sample toward the sun lies behind the prepass's surface by
// less than the thickness, then 0, faded out over the last tenth of the screen toward its
// edges. The ray starts 1.5 pixels above the receiver (a pixel's world size at its depth), so a
// lit surface never shadows itself; `contact::contact_ray` gives its samples on the CPU.
fn contact_shadow(rel: vec3<f32>, n: vec3<f32>) -> f32 {
    let dims = vec2<f32>(textureDimensions(contact_depth));
    let near = globals.contact_view.x;
    let receiver = globals.view_proj * vec4<f32>(rel, 1.0);
    let pixel = receiver.w * globals.contact_view.y / dims.y;
    let steps = u32(globals.contact.y + 0.5);
    let step = -globals.light.xyz * (globals.contact.z / f32(steps));
    let start = rel + n * (1.5 * pixel);
    for (var i = 1u; i <= steps; i = i + 1u) {
        let clip = globals.view_proj * vec4<f32>(start + step * f32(i), 1.0);
        let parallel = globals.contact_view.w > 0.5;
        if (!parallel && clip.w <= near) {
            break;
        }
        let ndc = clip.xy / clip.w;
        let edge = max(abs(ndc.x), abs(ndc.y));
        if (edge >= 1.0) {
            break;
        }
        let at = vec2<f32>(0.5 + 0.5 * ndc.x, 0.5 - 0.5 * ndc.y) * dims;
        let texel = min(vec2<u32>(at), vec2<u32>(dims) - vec2<u32>(1u));
        let distance = select(clip.w, linear_depth(clip.z, near), parallel);
        let behind = distance - linear_depth(textureLoad(contact_depth, texel, 0), near);
        if (behind > 0.0 && behind < globals.contact.w) {
            return 1.0 - clamp((1.0 - edge) * 10.0, 0.0, 1.0);
        }
    }
    return 1.0;
}

// The sun's shadow with the contact ray when it is on: the darker of the two.
fn sun_and_contact(rel: vec3<f32>, n: vec3<f32>) -> f32 {
    let lit = sun_shadow(rel, n);
    if (globals.contact.x > 0.5) {
        return min(lit, contact_shadow(rel, n));
    }
    return lit;
}

// The share of the ambient light the ambient occlusion takes from the fragment at `clip` (its
// position in the picture and its depth): the mean of the term over the 3x3 texels around it, each
// taken only where the prepass saw this surface, whose depth there follows from its slope across
// the picture. 0 where it saw another one: this fragment is not in the prepass, or at an edge.
fn occluded_share(clip: vec4<f32>) -> f32 {
    let slope = vec2<f32>(dpdx(clip.z), dpdy(clip.z));
    let size = vec2<i32>(textureDimensions(occlusion_map));
    let near = globals.contact_view.x;
    var lost = 0.0;
    var total = 0.0;
    for (var y = -1; y <= 1; y = y + 1) {
        for (var x = -1; x <= 1; x = x + 1) {
            let texel = vec2<i32>(clip.xy) + vec2<i32>(x, y);
            if (texel.x < 0 || texel.y < 0 || texel.x >= size.x || texel.y >= size.y) {
                continue;
            }
            let own = linear_depth(clip.z + dot(slope, vec2<f32>(f32(x), f32(y))), near);
            let seen = linear_depth(textureLoad(contact_depth, texel, 0), near);
            // Two centimetres and a hundredth of the distance.
            if (abs(seen - own) <= 0.02 + 0.01 * abs(own)) {
                let weight = f32((2 - abs(x)) * (2 - abs(y)));
                lost = lost + weight * (1.0 - textureLoad(occlusion_map, texel, 0).r);
                total = total + weight;
            }
        }
    }
    return lost / max(total, 1.0);
}

@fragment
fn fs(in: VertexOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let side = select(-1.0, 1.0, front) * in.mirror;
    let albedo = textureSample(albedo_texture, albedo_sampler, in.uv);
    let alpha = in.color.a * albedo.a;
    if (alpha < in.cutoff) {
        discard;
    }
    let lit_locally = globals.light_count.x > 0.5;
    if (globals.grade.z > 0.5) {
        let n = normalize(in.normal) * side;
        var sun = max(dot(n, -globals.light.xyz), 0.0);
        if (globals.shadow.x > 0.5) {
            sun = sun * sun_and_contact(in.rel, n);
        }
        var light = ambient_light(n) * globals.light.w + globals.sun.rgb * sun;
        if (globals.sky_sun.w > 0.5) {
            let lost = ambient_light(n) * (globals.light.w * occluded_share(in.clip));
            light = max(light - lost, vec3<f32>(0.0));
        }
        if (lit_locally) {
            light = light + local_lights(in.rel, n);
        }
        let surface = in.color.rgb * albedo.rgb * light;
        let seen = fogged(surface, in.rel) * globals.grade.x;
        return vec4<f32>(tone_map(seen, globals.grade.y), alpha);
    }
    var facing = max(dot(normalize(in.normal) * side, -globals.light.xyz), 0.0);
    if (globals.shadow.x > 0.5) {
        facing = facing * sun_and_contact(in.rel, normalize(in.normal) * side);
    }
    var shade = globals.light.w + (1.0 - globals.light.w) * facing;
    if (globals.sky_sun.w > 0.5) {
        shade = max(shade - globals.light.w * occluded_share(in.clip), 0.0);
    }
    var lit = in.color.rgb * albedo.rgb * shade * globals.grade.x;
    if (lit_locally) {
        let local = local_lights(in.rel, normalize(in.normal) * side);
        lit = lit + in.color.rgb * albedo.rgb * local * globals.grade.x;
    }
    return vec4<f32>(tone_map(lit, globals.grade.y), alpha);
}
