import atlas::surface;
// The surface of the engine's own material type, `standard`: the glTF metallic-roughness model
// with a normal map, occlusion and emission. Its parameters and slots are
// `MaterialType::standard` (`atlas-shader`); the accessors are generated from them.

fn surface(input: SurfaceInput) -> SurfaceOutput {
    let base_texel = sample_base_color(input.uv);
    let mr = sample_metallic_roughness(input.uv);
    let normal_texel = sample_normal(input.uv).xyz;
    let occlusion_texel = sample_occlusion(input.uv).r;
    let emissive_texel = sample_emissive(input.uv).rgb;
    let base = input.color * params_base_color() * base_texel;
    var out: SurfaceOutput;
    out.base_color = base.rgb;
    out.opacity = base.a;
    out.metallic = params_metallic() * mr.b;
    out.roughness = params_roughness() * mr.g;
    out.normal = input.normal;
    if (has_normal()) {
        out.normal = surface_normal_from_map(input, normal_texel, params_normal_scale());
    }
    out.occlusion = mix(1.0, occlusion_texel, params_occlusion_strength());
    out.emissive = params_emissive().rgb * emissive_texel;
    return out;
}
