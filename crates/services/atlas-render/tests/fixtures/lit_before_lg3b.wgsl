// Lit instanced meshes: the texture (white when an item has none) times the item colour, Lambert
// plus a constant ambient term, then exposure and a tone curve. With the scene lighting on
// (`grade.z`), the ambient is the hemisphere of the ground and zenith colours, the sun has a
// colour, and distance fog blends towards the horizon colour (see `lighting.rs`); off, the code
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
// term is the one from before shadows. The standard PBR material's entry points (`pbr.wgsl`) are
// appended to this file and share its globals and helpers.

struct Globals {
    view_proj: mat4x4<f32>,
    // xyz: direction the light travels; w: ambient.
    light: vec4<f32>,
    // x: exposure scale (2^ev); y: tone curve (0 none, 1 Reinhard, 2 ACES fit, 3 Khronos PBR
    // Neutral, 4 AgX); z: 1 when the scene lighting below is on.
    grade: vec4<f32>,
    // The scene lighting. rgb: zenith, horizon, ground, sun colour times intensity; w of the
    // zenith: fog start; w of the horizon: fog end.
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
    let model = mat4x4<f32>(in.model0, in.model1, in.model2, in.model3);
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

// AgX in Wrensch's polynomial fit, as `tonemap::agx` on the CPU.
fn agx(color: vec3<f32>) -> vec3<f32> {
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
    let curve = 15.5 * x4 * x2 - 40.14 * x4 * x + 31.96 * x4 - 6.868 * x2 * x + 0.4298 * x2
        + 0.1191 * x - vec3<f32>(0.00232);
    return min(pow(max(outset * curve, vec3<f32>(0.0)), vec3<f32>(2.2)), vec3<f32>(1.0));
}

// The same formulas as `tonemap::tone_map` on the CPU, in the same order of operations.
fn tone_map(c: vec3<f32>, curve: f32) -> vec3<f32> {
    if (curve < 0.5) {
        return c;
    }
    if (curve < 1.5) {
        return c / (vec3<f32>(1.0) + c);
    }
    if (curve > 3.5) {
        return agx(c);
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
    if (c + 1u < count) {
        let start = globals.shadow_near[c + 1u];
        let end = globals.shadow_far[c];
        if (d > start && end > start) {
            let t = (d - start) / (end - start);
            return mix(lit, cascade_shadow(c + 1u, rel, n), t);
        }
    }
    return lit;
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
            sun = sun * sun_shadow(in.rel, n);
        }
        let sky = mix(globals.ground.rgb, globals.zenith.rgb, 0.5 + 0.5 * n.y);
        var light = sky * globals.light.w + globals.sun.rgb * sun;
        if (lit_locally) {
            light = light + local_lights(in.rel, n);
        }
        let surface = in.color.rgb * albedo.rgb * light;
        let fog = fog_factor(length(in.rel), globals.zenith.w, globals.horizon.w);
        let fogged = mix(surface, globals.horizon.rgb, fog) * globals.grade.x;
        return vec4<f32>(tone_map(fogged, globals.grade.y), alpha);
    }
    var facing = max(dot(normalize(in.normal) * side, -globals.light.xyz), 0.0);
    if (globals.shadow.x > 0.5) {
        facing = facing * sun_shadow(in.rel, normalize(in.normal) * side);
    }
    let shade = globals.light.w + (1.0 - globals.light.w) * facing;
    var lit = in.color.rgb * albedo.rgb * shade * globals.grade.x;
    if (lit_locally) {
        let local = local_lights(in.rel, normalize(in.normal) * side);
        lit = lit + in.color.rgb * albedo.rgb * local * globals.grade.x;
    }
    return vec4<f32>(tone_map(lit, globals.grade.y), alpha);
}
