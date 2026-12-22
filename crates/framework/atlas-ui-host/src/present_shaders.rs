//! The shader texts of the presenter (`Presenter`, feature `present`). They are here without the
//! feature, so a tool checks them without building the graphics code.

const SHADER: &str = "
@group(0) @binding(0) var image: texture_2d<f32>;
@group(0) @binding(1) var under: texture_2d<f32>;
@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    var p = array<vec2<f32>, 3>(vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
    return vec4<f32>(p[i], 0.0, 1.0);
}
fn encode(l: f32) -> f32 {
    if (l <= 0.0031308) { return l * 12.92; }
    return 1.055 * pow(l, 1.0 / 2.4) - 0.055;
}
fn decode(c: f32) -> f32 {
    if (c <= 0.04045) { return c / 12.92; }
    return pow((c + 0.055) / 1.055, 2.4);
}
fn bytes(v: vec4<f32>) -> vec4<u32> {
    return vec4<u32>(round(clamp(v, vec4<f32>(0.0), vec4<f32>(1.0)) * 255.0));
}
@fragment fn fs(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(at.xy);
    let s = bytes(textureLoad(image, p, 0));
    var b = textureLoad(under, p, 0);
    if (SRGB) { b = vec4<f32>(encode(b.r), encode(b.g), encode(b.b), b.a); }
    let d = bytes(b);
    let o = min(s + (d * (255u - s.a) + vec4<u32>(127u)) / 255u, vec4<u32>(255u));
    var c = vec4<f32>(o) / 255.0;
    if (SRGB) { c = vec4<f32>(decode(c.r), decode(c.g), decode(c.b), c.a); }
    return c;
}
"; // fixed: the image laid over the layers by the painter's rule, in sRGB bytes

pub(crate) const LAYER_SHADER: &str = "
@group(0) @binding(0) var image: texture_2d<f32>;
@group(0) @binding(1) var pick: sampler;
@group(0) @binding(2) var<uniform> rect: vec4<f32>;
struct Out { @builtin(position) at: vec4<f32>, @location(0) uv: vec2<f32> };
@vertex fn vs(@builtin(vertex_index) i: u32) -> Out {
    var c = array<vec2<f32>, 6>(vec2(0.0, 0.0), vec2(1.0, 0.0), vec2(0.0, 1.0),
                                vec2(0.0, 1.0), vec2(1.0, 0.0), vec2(1.0, 1.0));
    let k = c[i];
    var o: Out;
    o.at = vec4<f32>(mix(rect.x, rect.z, k.x), mix(rect.y, rect.w, k.y), 0.0, 1.0);
    o.uv = k;
    return o;
}
@fragment fn fs(o: Out) -> @location(0) vec4<f32> {
    return vec4<f32>(textureSample(image, pick, o.uv).rgb, 1.0);
}
"; // fixed: a texture over its rectangle (the presenter layers)

/// The shader that lays the image over the layers, for an sRGB target or a plain one.
pub(crate) fn present_source(srgb: bool) -> String {
    format!("const SRGB: bool = {srgb};{SHADER}")
}

/// Every shader the presenter builds: its name, the place of its text and the text. The check of
/// the engine's shaders reads this, so a new shader goes here too.
#[must_use]
pub fn shader_modules() -> [(&'static str, &'static str, String); 3] {
    const PRESENT: &str = "atlas-ui-host/src/present_shaders.rs#SHADER"; // fixed: the place of the text
    const LAYER: &str = "atlas-ui-host/src/present_shaders.rs#LAYER_SHADER"; // fixed: the place of the text
    [
        ("atlas::ui_present", PRESENT, present_source(false)),
        ("atlas::ui_present_srgb", PRESENT, present_source(true)),
        ("atlas::ui_layer", LAYER, LAYER_SHADER.to_owned()),
    ]
}
