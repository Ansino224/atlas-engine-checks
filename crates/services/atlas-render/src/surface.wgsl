// What the `surface` function of a material type takes and gives (`pbr.wgsl` calls it), its
// defaults and the normal map. A project's module may import this file (`atlas::surface`).

// What a surface is told about the point it is drawn at.
struct SurfaceInput {
    uv: vec2<f32>,
    // The colour of the draw, linear; a surface that ignores it cannot be tinted.
    color: vec4<f32>,
    // The unit normal of the mesh in world space, towards the viewer.
    normal: vec3<f32>,
    // xyz: the tangent in world space, zero for a mesh without; w: the bitangent's sign.
    tangent: vec4<f32>,
    // 1 on the side the triangle faces, -1 on its back.
    side: f32,
    // The point relative to the camera, in world space, metres.
    world_rel: vec3<f32>,
    // The point in the mesh's own space: what a pattern that stays on the object reads.
    position: vec3<f32>,
};

// What a surface answers. The template clamps metallic and roughness; the normal must be of
// unit length (`surface_normal_from_map` gives one).
struct SurfaceOutput {
    // Linear colour and how opaque the point is.
    base_color: vec3<f32>,
    opacity: f32,
    metallic: f32,
    roughness: f32,
    normal: vec3<f32>,
    // Light the surface gives off, linear.
    emissive: vec3<f32>,
    // How much of the ambient light reaches the point, 0 to 1.
    occlusion: f32,
};

// A dielectric of the draw's colour and medium roughness.
fn surface_defaults(input: SurfaceInput) -> SurfaceOutput {
    var out: SurfaceOutput;
    out.base_color = input.color.rgb;
    out.opacity = input.color.a;
    out.metallic = 0.0;
    out.roughness = 0.5;
    out.normal = input.normal;
    out.emissive = vec3<f32>(0.0);
    out.occlusion = 1.0;
    return out;
}

// The normal a texel of a tangent-space normal map turns the surface to (+X right, +Y up the
// picture, +Z out of the surface), its x and y times `scale`; the mesh's own normal for a mesh
// without tangents.
fn surface_normal_from_map(input: SurfaceInput, texel: vec3<f32>, scale: f32) -> vec3<f32> {
    if (length(input.tangent.xyz) <= 1.0e-6) {
        return input.normal;
    }
    let mapped = texel * 2.0 - vec3<f32>(1.0);
    let t = normalize(input.tangent.xyz - input.normal * dot(input.normal, input.tangent.xyz));
    let b = cross(input.normal, t) * select(-1.0, 1.0, input.tangent.w >= 0.0) * input.side;
    let m = vec3<f32>(mapped.xy * scale, mapped.z);
    return normalize(t * m.x + b * m.y + input.normal * m.z);
}
