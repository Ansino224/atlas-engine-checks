// Lit instanced meshes: the texture (white when an item has none) times the item colour, Lambert
// plus a constant ambient term, then exposure and a tone curve.
// World positions are camera-relative. Normals go through the normal matrix (|det| times the
// inverse transpose of the model's 3x3 part, so non-uniform scale lights correctly); a face
// seen from behind (double-sided meshes) is lit with its normal flipped. The w of the first
// normal-matrix column is the sign of the model determinant: a mirrored instance reaches the
// screen with its winding reversed, so `front_facing` is reversed too.

struct Globals {
    view_proj: mat4x4<f32>,
    // xyz: direction the light travels; w: ambient.
    light: vec4<f32>,
    // x: exposure scale (2^ev); y: tone curve (0 none, 1 Reinhard, 2 ACES fit).
    grade: vec4<f32>,
};
@group(0) @binding(0) var<uniform> globals: Globals;
@group(0) @binding(1) var albedo_texture: texture_2d<f32>;
@group(0) @binding(2) var albedo_sampler: sampler;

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
};

@vertex
fn vs(in: VertexIn) -> VertexOut {
    let model = mat4x4<f32>(in.model0, in.model1, in.model2, in.model3);
    var out: VertexOut;
    out.clip = globals.view_proj * (model * vec4<f32>(in.position, 1.0));
    out.normal = mat3x3<f32>(in.normal0.xyz, in.normal1.xyz, in.normal2.xyz) * in.normal;
    out.mirror = in.normal0.w;
    out.color = in.color;
    out.uv = in.uv;
    return out;
}

// The same formulas as `tonemap::tone_map` on the CPU, in the same order of operations.
fn tone_map(c: vec3<f32>, curve: f32) -> vec3<f32> {
    if (curve < 0.5) {
        return c;
    }
    if (curve < 1.5) {
        return c / (vec3<f32>(1.0) + c);
    }
    let numerator = c * (2.51 * c + vec3<f32>(0.03));
    let denominator = c * (2.43 * c + vec3<f32>(0.59)) + vec3<f32>(0.14);
    return clamp(numerator / denominator, vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fs(in: VertexOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let side = select(-1.0, 1.0, front) * in.mirror;
    let facing = max(dot(normalize(in.normal) * side, -globals.light.xyz), 0.0);
    let shade = globals.light.w + (1.0 - globals.light.w) * facing;
    let albedo = textureSample(albedo_texture, albedo_sampler, in.uv);
    let lit = in.color.rgb * albedo.rgb * shade * globals.grade.x;
    return vec4<f32>(tone_map(lit, globals.grade.y), in.color.a * albedo.a);
}
