//! The shader variants measured: the engine's lit template and standard surface with three
//! options written into a copy of their text, each as `static` text, as `specialize` (a WGSL
//! `override`) or as `dynamic` (a branch on the material's block). The engine's own files are
//! not changed; a test holds the copy against them.

use std::fmt::Write as _;

use atlas_core::{AtlasError, Result};
use atlas_render::{shader_modules, Surface, SurfaceMaterial};
use atlas_shader::{compose_material, Library, MaterialType, Param, ParamKind};

/// The options, each one kind of cost: a few instructions (the widening of the specular lobe),
/// four texture reads (metallic-roughness, normal, occlusion, emission), and a branch for every
/// light of the loop (the second lobe of a clear coat, which the engine does not draw yet).
pub const OPTIONS: [&str; 3] = ["specular_aa", "maps", "coat"];
const SPECULAR_AA: usize = 0;
const MAPS: usize = 1;
/// The place of the clear coat in [`OPTIONS`].
pub const COAT: usize = 2;

/// The values of the material.
pub const BASE: [f32; 4] = [0.8, 0.7, 0.6, 1.0];
/// The factor of the emissive texture.
pub const EMISSIVE: [f32; 3] = [0.3, 0.2, 0.1];
/// The factor of the metallic texture.
pub const METALLIC: f32 = 0.6;
/// The factor of the roughness texture.
pub const ROUGHNESS: f32 = 0.3;

/// How an option is in the shader.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Mode {
    /// Text that is there or not: a module and pipelines per value.
    Static,
    /// A pipeline constant: pipelines per value, one module.
    Specialize,
    /// A value of the material: nothing per value, a branch in the shader.
    Dynamic,
}

/// One shader: the mode and the value of each option.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Variant {
    /// How each option is in the shader.
    pub modes: [Mode; OPTIONS.len()],
    /// Which options are on.
    pub on: [bool; OPTIONS.len()],
}

/// A row of the table: what is switched, and whether it is on; every other option is on.
#[derive(Clone, Copy, Debug)]
pub struct Case {
    /// An option, or `all`.
    pub name: &'static str,
    /// The options the row switches and whose mode it compares.
    pub set: [bool; OPTIONS.len()],
    /// Their value.
    pub on: bool,
}

/// The rows: every option on then off, and all of them together.
pub fn rows() -> Vec<Case> {
    let one = |at: usize| (OPTIONS[at], std::array::from_fn(|option| option == at));
    (0..OPTIONS.len())
        .map(one)
        .chain([("all", [true; OPTIONS.len()])])
        .flat_map(|(name, set)| [true, false].map(|on| Case { name, set, on }))
        .collect()
}

/// The variants of a row: its options `static`, `specialize` and `dynamic` with the others as
/// text, and the root ubershader, where every option is `dynamic`.
pub fn cells(case: &Case) -> [Variant; 4] {
    let on = case.set.map(|switched| case.on || !switched);
    let with = |mode| Variant {
        modes: case
            .set
            .map(|switched| if switched { mode } else { Mode::Static }),
        on,
    };
    [
        with(Mode::Static),
        with(Mode::Specialize),
        with(Mode::Dynamic),
        Variant {
            modes: [Mode::Dynamic; OPTIONS.len()],
            on,
        },
    ]
}

/// `text` with `from`, which must be there once, replaced by `to`.
fn replace_once(text: &str, from: &str, to: &str) -> Result<String> {
    if text.matches(from).count() == 1 {
        Ok(text.replace(from, to))
    } else {
        Err(AtlasError::Internal(format!(
            "the lit template changed; not there once: {from}"
        )))
    }
}

impl Variant {
    /// The variant with the same shader text whose `dynamic` options are on: their value is
    /// the material's, so the two share one build.
    pub fn program(mut self) -> Self {
        for (on, mode) in self.on.iter_mut().zip(self.modes) {
            *on |= mode == Mode::Dynamic;
        }
        self
    }

    /// `body` under the option, as its mode says.
    fn guard(self, option: usize, body: &str) -> String {
        let name = OPTIONS[option];
        match (self.modes[option], self.on[option]) {
            (Mode::Static, false) => String::new(),
            (Mode::Static, true) => format!("{{ {body} }}\n"),
            (Mode::Specialize, _) => format!("if (use_{name}) {{ {body} }}\n"),
            (Mode::Dynamic, _) => format!("if (params_use_{name}()) {{ {body} }}\n"),
        }
    }

    /// The standard surface, its four data textures under an option.
    fn surface_module(self) -> String {
        let mut text = "import atlas::surface;\n".to_owned();
        for (option, name) in OPTIONS.iter().enumerate() {
            if self.modes[option] == Mode::Specialize {
                let _ = writeln!(text, "override use_{name}: bool = {};", self.on[option]);
            }
        }
        let maps = self.guard(
            MAPS,
            "let mr = sample_metallic_roughness(input.uv);
            let texel = sample_normal(input.uv).xyz;
            let occlusion = sample_occlusion(input.uv).r;
            out.emissive = out.emissive * sample_emissive(input.uv).rgb;
            out.metallic = out.metallic * mr.b;
            out.roughness = out.roughness * mr.g;
            out.normal = surface_normal_from_map(input, texel, params_normal_scale());
            out.occlusion = mix(1.0, occlusion, params_occlusion_strength());",
        );
        let _ = write!(
            text,
            "fn surface(input: SurfaceInput) -> SurfaceOutput {{
    let base = input.color * params_base_color() * sample_base_color(input.uv);
    var out = surface_defaults(input);
    out.base_color = base.rgb;
    out.opacity = base.a;
    out.metallic = params_metallic();
    out.roughness = params_roughness();
    out.emissive = params_emissive().rgb;
    {maps}    return out;
}}
"
        );
        text
    }

    /// The engine's lit template with the other two options in it, and a branch that is never
    /// taken with `salt` in it (0: without), so that no cache has seen the shader.
    fn template(self, text: &str, salt: u32) -> Result<String> {
        let widened = "filtered_alpha2(clamp(s.roughness, 0.0, 1.0), n);";
        let text = replace_once(
            text,
            &format!("    let a2 = {widened}\n"),
            &format!(
                "    let narrow = clamp(s.roughness, MIN_ROUGHNESS, 1.0);
    var a2 = narrow * narrow * narrow * narrow;
    {}",
                self.guard(SPECULAR_AA, &format!("a2 = {widened}"))
            ),
        )?;
        let before_loop = "    let count = u32(globals.light_count.x);\n";
        let sun = "colour = colour + coat_light(geometric, v, l_sun, sun_radiance * shadow);";
        let text = replace_once(
            &text,
            before_loop,
            &format!("    {}{before_loop}", self.guard(COAT, sun)),
        )?;
        let of_light = "        colour = colour + pbr_light(n, v, l, diffuse, f0, a2, light.color.rgb * (attenuation * cone));\n";
        let coat = "colour = colour + coat_light(geometric, v, l, light.color.rgb * (attenuation * cone));";
        let text = replace_once(
            &text,
            of_light,
            &format!("{of_light}        {}", self.guard(COAT, coat)),
        )?;
        let text = if (self.modes[COAT], self.on[COAT]) == (Mode::Static, false) {
            text
        } else {
            let entry = "@fragment\nfn fs_pbr(";
            let lobe = "fn coat_light(n: vec3<f32>, v: vec3<f32>, l: vec3<f32>, radiance: vec3<f32>) -> vec3<f32> {
    let r = clamp(params_coat_roughness(), MIN_ROUGHNESS, 1.0);
    return params_coat() * pbr_light(n, v, l, vec3<f32>(0.0), vec3<f32>(0.04), r * r * r * r, radiance);
}
";
            replace_once(&text, entry, &format!("{lobe}{entry}"))?
        };
        if salt == 0 {
            return Ok(text);
        }
        let emission = "    colour = colour + s.emissive;\n";
        let never = format!(
            "    if (globals.light_count.x < -{salt}.0) {{ return vec4<f32>({salt}.0); }}\n"
        );
        replace_once(&text, emission, &format!("{emission}{never}"))
    }

    /// The modules of the variant by name: the surface and the template that stands in for the
    /// engine's.
    fn modules(self, salt: u32) -> Result<[(String, String, String); 2]> {
        let engine = shader_modules().iter().find(|m| m.0 == "atlas::pbr");
        let engine = engine.map_or("", |m| m.2);
        Ok([
            ("bench::options", self.surface_module()),
            ("atlas::pbr", self.template(engine, salt)?),
        ]
        .map(|(name, text)| (name.to_owned(), format!("{name}.wgsl"), text)))
    }

    /// The variant composed and ready to draw with `textures`, one per slot of the standard type.
    pub fn material(self, salt: u32, textures: [Option<usize>; 5]) -> Result<SurfaceMaterial> {
        Ok(SurfaceMaterial {
            surface: Surface::compile(material_type()?, &self.modules(salt)?)?,
            params: self.params(),
            textures: textures.to_vec(),
            options: 0,
        })
    }

    /// The composed WGSL of [`Variant::material`].
    pub fn wgsl(self, salt: u32) -> Result<String> {
        let mut library = Library::new();
        for (name, file, text) in shader_modules() {
            library.add(name, file, text);
        }
        for (name, file, text) in self.modules(salt)? {
            library.add(&name, &file, &text);
        }
        let composed = compose_material(&library, "atlas::pbr", &material_type()?)?;
        Ok(composed.text().to_owned())
    }

    /// The values of the variant's material, one per parameter of its type.
    fn params(self) -> Vec<[f64; 4]> {
        let number = |v: f32| [f64::from(v), 0.0, 0.0, 0.0];
        let [r, g, b] = EMISSIVE.map(f64::from);
        let mut params = vec![
            BASE.map(f64::from),
            [r, g, b, 1.0],
            number(METALLIC),
            number(ROUGHNESS),
            number(1.0),
            number(1.0),
            number(0.8),
            number(0.2),
        ];
        params.extend(self.on.map(|on| number(f32::from(u8::from(on)))));
        params
    }
}

/// The type of every variant: the standard one with a clear coat and the options.
fn material_type() -> Result<MaterialType> {
    let standard = MaterialType::standard();
    let mut params = standard.params().to_vec();
    let added = |name: &str, kind| Param {
        id: format!("p_{name}"),
        name: name.to_owned(),
        kind,
        colour: false,
        default: [0.0; 4],
        range: None,
    };
    params.extend(["coat", "coat_roughness"].map(|name| added(name, ParamKind::F32)));
    params.extend(OPTIONS.map(|name| added(&format!("use_{name}"), ParamKind::Bool)));
    MaterialType::new(
        "shader_modes",
        "bench::options",
        params,
        standard.textures().to_vec(),
    )
}
