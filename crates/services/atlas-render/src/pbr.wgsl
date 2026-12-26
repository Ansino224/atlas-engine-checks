import atlas::lit_common;
import atlas::surface;
// The lit template of the material types (`surface.rs`): the vertex stage and the lighting. It
// calls `surface`, the function of the type: `standard.wgsl` for the standard PBR material, a
// project's `.wgsl` for a type of its own (`surface.wgsl` says what it takes and gives). This
// file imports `shader.wgsl` (`atlas::lit_common`): it uses its globals, the base-colour texture at bindings 1
// and 2, the shadow atlas at 3 and 4, the contact prepass at 14, and its helpers (tone curves,
// fog, the local lights' falloff and cone, `sun_and_contact`).
//
// Lighting: Lambert diffuse and GGX specular with the height-correlated Smith visibility and
// Schlick's Fresnel (the glTF specification's model), in the renderer's light units (a light of
// radiance E lights a white Lambert surface facing it to E, as the plain lit shader does). With
// the scene lighting off, the ambient is the constant `light.w` and the sun is `1 - light.w`
// (the plain shader's split); on, the ambient is the hemisphere and the sun its colour. The
// ambient's specular part reflects the hemisphere by the lobe's own share of it (`lobe_share`).
// The diffuse part gets only the light the lobe leaves, so a white surface in a white world gives
// back what it gets (SH-23, `furnace_tests.rs`). Occlusion, the material's and the screen's
// (`ao.rs`), darkens the ambient only. Specular
// anti-aliasing widens the lobe where the normal changes fast across a pixel
// (`material::specular_aa_roughness` on the CPU).

const PI: f32 = 3.14159265358979;
const MIN_ROUGHNESS: f32 = 0.045;
const SPECULAR_AA_VARIANCE: f32 = 0.25;
const SPECULAR_AA_LIMIT: f32 = 0.18;

struct PbrIn {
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
    @location(11) tangent: vec4<f32>,
};

struct PbrOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) color: vec4<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) @interpolate(flat) mirror: f32,
    @location(4) rel: vec3<f32>,
    @location(5) @interpolate(flat) cutoff: f32,
    // xyz: the tangent in world space; w: the bitangent's sign, mirror included.
    @location(6) tangent: vec4<f32>,
    // The vertex in the mesh's own space.
    @location(7) local: vec3<f32>,
};

@vertex
fn vs_pbr(in: PbrIn) -> PbrOut {
    let model = placed(mat4x4<f32>(in.model0, in.model1, in.model2, in.model3), in.normal2.w);
    var out: PbrOut;
    let world = model * vec4<f32>(in.position, 1.0);
    out.clip = globals.view_proj * world;
    out.normal = mat3x3<f32>(in.normal0.xyz, in.normal1.xyz, in.normal2.xyz) * in.normal;
    out.mirror = in.normal0.w;
    out.color = in.color;
    out.uv = in.uv;
    out.rel = world.xyz;
    out.local = in.position;
    out.cutoff = in.normal1.w;
    let linear = mat3x3<f32>(in.model0.xyz, in.model1.xyz, in.model2.xyz);
    out.tangent = vec4<f32>(linear * in.tangent.xyz, in.tangent.w * in.normal0.w);
    return out;
}

// `material::specular_aa_roughness` on the CPU: alpha squared after the filter.
fn filtered_alpha2(roughness: f32, n: vec3<f32>) -> f32 {
    let dndx = dpdx(n);
    let dndy = dpdy(n);
    let variance = SPECULAR_AA_VARIANCE * (dot(dndx, dndx) + dot(dndy, dndy));
    let kernel = min(2.0 * variance, SPECULAR_AA_LIMIT);
    let r = clamp(roughness, MIN_ROUGHNESS, 1.0);
    return clamp(r * r * r * r + kernel, 0.0, 1.0);
}

// Diffuse plus specular of one light of `radiance` from direction `l` (towards the light).
fn pbr_light(n: vec3<f32>, v: vec3<f32>, l: vec3<f32>, diffuse: vec3<f32>, f0: vec3<f32>,
             a2: f32, radiance: vec3<f32>) -> vec3<f32> {
    let n_dot_l = max(dot(n, l), 0.0);
    if (n_dot_l <= 0.0) {
        return vec3<f32>(0.0);
    }
    let h = normalize(l + v);
    let n_dot_v = max(dot(n, v), 1.0e-4);
    let n_dot_h = max(dot(n, h), 0.0);
    let v_dot_h = max(dot(v, h), 0.0);
    // The sine by the cross product: one less the cosine squared has no digits left in a narrow lobe.
    let across = cross(n, h);
    let d_den = n_dot_h * n_dot_h * a2 + dot(across, across);
    let d = a2 / (PI * d_den * d_den);
    let vis_v = n_dot_l * sqrt(n_dot_v * n_dot_v * (1.0 - a2) + a2);
    let vis_l = n_dot_v * sqrt(n_dot_l * n_dot_l * (1.0 - a2) + a2);
    let vis = 0.5 / max(vis_v + vis_l, 1.0e-6);
    // A guard: towards a light at the eye the cosine may round past one, and WGSL leaves the power
    // of a number below zero undefined.
    let f = f0 + (vec3<f32>(1.0) - f0) * pow(max(1.0 - v_dot_h, 0.0), 5.0);
    return (diffuse + PI * d * vis * f) * n_dot_l * radiance;
}

// What the lobe of `pbr_light` gives back of a white world's light. x: of a surface with f0 = 1,
// by one bounce; y: the part of it that Schlick's rise towards the edge weighs, so a surface of
// any f0 gives back f0 * (x - y) + y. A fit of the lobe's integral over roughness 0.045 to 1 and
// views up to 87 degrees: x is at most 0.003 under it and 0.014 over it, y 0.003 and 0.010.
fn lobe_share(n_dot_v: f32, roughness: f32) -> vec2<f32> {
    let a = roughness * roughness;
    let g = n_dot_v / (n_dot_v + a);
    let lost = g * (1.0 - g) * (a * a * (4.879 - 1.552 * a + g * (11.267 * g - 7.565))
        + g * (1.236 - 1.586 * g * g));
    let m = 1.0 - n_dot_v;
    let rise = 1.184 + roughness * (-3.373 + roughness * (3.431 - 1.192 * roughness))
        + g * g * (3.363 * g * roughness - 0.18);
    return vec2<f32>(1.0 - max(lost, 0.0), 0.0023 + m * m * m * m * m * rise);
}

// The colour of the diffuse part beside a lobe of `share`: of a dielectric what the lobe (f0 0.04)
// lets in, of a metal what the lobe loses between its bumps, coloured by a second bounce. It
// depends on the view alone, so light and eye cannot trade places (L-render-30).
fn diffuse_color(base: vec3<f32>, metallic: f32, share: vec2<f32>) -> vec3<f32> {
    let let_in = 1.0 - mix(share.y, share.x, 0.04);
    return base * ((1.0 - metallic) * let_in + metallic * (1.0 - share.x) * base);
}

@fragment
fn fs_pbr(in: PbrOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let side = select(-1.0, 1.0, front) * in.mirror;
    let geometric = normalize(in.normal) * side;
    // Every texture and derivative is read first, in uniform control flow.
    var input: SurfaceInput;
    input.uv = in.uv;
    input.color = in.color;
    input.normal = geometric;
    input.tangent = in.tangent;
    input.side = side;
    input.world_rel = in.rel;
    input.position = in.local;
    let s = surface(input);
    let n = s.normal;
    let a2 = filtered_alpha2(clamp(s.roughness, 0.0, 1.0), n);
    if (s.opacity < in.cutoff) {
        discard;
    }
    let metallic = clamp(s.metallic, 0.0, 1.0);
    let f0 = mix(vec3<f32>(0.04), s.base_color, metallic);
    var v = normalize(-in.rel);
    if (globals.grade.w > 0.5) {
        v = -view_forward();
    }
    let share = lobe_share(max(dot(n, v), 1.0e-4), sqrt(sqrt(a2)));
    let diffuse = diffuse_color(s.base_color, metallic, share);

    let scene = globals.grade.z > 0.5;
    var sun_radiance = vec3<f32>(1.0 - globals.light.w);
    var ambient_up = vec3<f32>(globals.light.w);
    var ambient_reflected = vec3<f32>(globals.light.w);
    if (scene) {
        sun_radiance = globals.sun.rgb;
        let r = reflect(-v, n);
        // What a smooth surface mirrors is the sky itself, a rough one its blur.
        let sky_r = mix(sky_color(r.y), ambient_light(r), sqrt(sqrt(a2)));
        ambient_up = ambient_light(n) * globals.light.w;
        ambient_reflected = sky_r * globals.light.w;
    }
    var shadow = 1.0;
    if (globals.shadow.x > 0.5) {
        shadow = sun_and_contact(in.rel, geometric);
    }
    let l_sun = -globals.light.xyz;
    var colour = pbr_light(n, v, l_sun, diffuse, f0, a2, sun_radiance * shadow);
    let count = u32(globals.light_count.x);
    for (var i = 0u; i < min(count, 8u); i = i + 1u) {
        let light = globals.lights[i];
        let to = light.position.xyz - in.rel;
        let d2 = dot(to, to);
        let d = sqrt(d2);
        let l = to / max(d, 1.0e-6);
        let attenuation = range_window(d, light.position.w) / max(d2, 1.0e-4);
        var cone = 1.0;
        if (light.color.w > 0.5) {
            cone = spot_cone(dot(-l, light.axis.xyz), light.cone.x, light.axis.w);
        }
        colour = colour + pbr_light(n, v, l, diffuse, f0, a2, light.color.rgb * (attenuation * cone));
    }
    let reflected = f0 * (share.x - share.y) + vec3<f32>(share.y);
    var arrives = s.occlusion;
    if (globals.sky_sun.w > 0.5) {
        arrives = arrives * (1.0 - occluded_share(in.clip));
    }
    colour = colour + (diffuse * ambient_up + reflected * ambient_reflected) * arrives;
    colour = colour + s.emissive;
    if (scene) {
        colour = fogged(colour, in.rel);
    }
    return vec4<f32>(tone_map(colour * globals.grade.x, globals.grade.y), s.opacity);
}
