//! The readers of the `material_type` and `material` documents: what they read, the defaults,
//! what they refuse (`ATL-MATERIAL-0001` to `0003`, naming the file and the field) and damaged
//! text.

#![expect(clippy::float_cmp, reason = "the values are written and read exactly")]

use atlas_core::fuzz::mutations;
use atlas_core::AtlasError;
use atlas_shader::{
    Features, MaterialType, OptionKind, OptionMode, ParamKind, TextureRole, DEFAULT_MODE,
};

use crate::testutil::Scratch;
use crate::{
    material_of, material_type_of, reach_products, EntryKind, MaterialRules, Packed, Project,
    ProjectPath,
};

const TYPE: &str = "//! atlas material_type 1\n{ id: \"mt_paint0001\", template: \"project::paint\",\n  params: [\n    { id: \"p_tint\", name: \"tint\", kind: \"color\", default: [1, 0.5, 0] },\n    { id: \"p_gloss\", name: \"gloss\", kind: \"f32\", range: [0, 2], default: 1.5 },\n    { id: \"p_count\", name: \"count\", kind: \"i32\", default: -3 },\n    { id: \"p_bits\", name: \"bits\", kind: \"u32\" },\n    { id: \"p_on\", name: \"on\", kind: \"bool\" },\n    { id: \"p_size\", name: \"size\", kind: \"vec2\", range: [-1, 1], default: [1, -1] },\n  ],\n  textures: [ { id: \"t_base\", name: \"picture\", role: \"base_color\" },\n    { id: \"t_mask\", name: \"mask\", role: \"mask\" } ] }\n";

fn ty() -> MaterialType {
    material_type_of("materials/paint.material-type.atl", TYPE).unwrap()
}

fn material(body: &str) -> String {
    format!("//! atlas material 1\n{{ type: \"materials/paint.material-type.atl\", {body} }}\n")
}

/// The code, and that the message names the file and the field.
fn refused(error: &AtlasError, file: &str, field: &str) -> String {
    let said = error.to_string();
    assert!(
        said.contains(file) && said.contains(&format!("({field})")),
        "{field}: {said}"
    );
    error.code().to_string()
}

#[test]
fn a_type_reads_its_parameters_and_slots() {
    let ty = ty();
    assert_eq!(ty.file(), "materials/paint.material-type.atl");
    assert_eq!(ty.params().len(), 6);
    // A colour is written as a picture editor shows it and kept as light.
    let tint = &ty.params()[0];
    assert!(tint.colour && tint.kind == ParamKind::Vec4);
    assert_eq!(
        (tint.default[0], tint.default[2], tint.default[3]),
        (1.0, 0.0, 1.0)
    );
    assert!((tint.default[1] - 0.214_041).abs() < 1e-5, "{tint:?}");
    assert_eq!(ty.params()[2].default[0], -3.0);
    assert_eq!(ty.params()[5].default[..2], [1.0, -1.0]);
    assert_eq!(ty.textures()[1].role, TextureRole::Mask);
    let bare = "//! atlas material_type 1\n{ template: \"project::paint\" }\n";
    let bare = material_type_of("a.atl", bare).unwrap();
    assert!(bare.params().is_empty() && bare.textures().is_empty());
}

#[test]
fn a_material_takes_its_values_and_the_defaults_of_its_type() {
    let text = material(
        "params: { p_gloss: 2, p_tint: [0, 1, 0.5, 0.25], p_on: true, p_bits: 4294967295 }, textures: { t_mask: \"tex/mask.png\", t_base: \"\" }",
    );
    let values = material_of("a.material.atl", &text)
        .unwrap()
        .resolve(&ty())
        .unwrap();
    assert_eq!(values.params[1][0], 2.0);
    let tint = values.params[0];
    assert_eq!(
        (tint[0], tint[1], tint[3]),
        (0.0, 1.0, 0.25),
        "alpha is no light"
    );
    assert!((tint[2] - 0.214_041).abs() < 1e-5);
    assert_eq!(values.params[2][0], -3.0, "the default");
    assert_eq!(values.params[3][0], 4_294_967_295.0);
    assert_eq!(values.params[4][0], 1.0);
    assert_eq!(values.textures, [None, Some("tex/mask.png".to_owned())]);
}

#[test]
fn the_standard_type_takes_a_material() {
    let text = "//! atlas material 1\n{ type: \"standard\", params: { p_metallic: 1, p_roughness: 0.2 } }\n";
    let standard = MaterialType::standard();
    let values = material_of("gold.material.atl", text)
        .unwrap()
        .resolve(&standard)
        .unwrap();
    let at = |id: &str| standard.params().iter().position(|p| p.id == id).unwrap();
    assert_eq!(values.params[at("p_metallic")][0], 1.0);
    assert_eq!(values.params[at("p_roughness")][0], 0.2);
    assert_eq!(values.params[at("p_base_color")], [1.0; 4]);
}

#[test]
fn unknown_parameter_in_material_is_atl_material_0001() {
    for (field, body) in [
        ("params.p_shine", "params: { p_shine: 1 }"),
        // The name is for people; the id is what a document says.
        ("params.gloss", "params: { gloss: 1 }"),
        ("textures.t_bumps", "textures: { t_bumps: \"a.png\" }"),
    ] {
        let read = material_of("paint/red.material.atl", &material(body)).unwrap();
        let error = read.resolve(&ty()).unwrap_err();
        assert_eq!(
            refused(&error, "paint/red.material.atl", field),
            "ATL-MATERIAL-0001"
        );
    }
}

#[test]
fn a_bad_material_names_its_field() {
    for (code, field, body) in [
        ("0001", "color", "color: [1, 1, 1]"),
        ("0001", "params", "params: [1]"),
        ("0001", "textures", "textures: \"a.png\""),
        ("0001", "id", "id: 4"),
        (
            "0002",
            "textures.t_base",
            "textures: { t_base: \"../a.png\" }",
        ),
        ("0003", "textures.t_base", "textures: { t_base: 3 }"),
        ("0003", "params.p_gloss", "params: { p_gloss: 2.001 }"),
        ("0003", "params.p_gloss", "params: { p_gloss: -0.001 }"),
        ("0003", "params.p_gloss", "params: { p_gloss: \"high\" }"),
        ("0003", "params.p_gloss", "params: { p_gloss: [1] }"),
        ("0003", "params.p_count", "params: { p_count: 1.5 }"),
        ("0003", "params.p_count", "params: { p_count: 2147483648 }"),
        ("0003", "params.p_bits", "params: { p_bits: -1 }"),
        ("0003", "params.p_bits", "params: { p_bits: 4294967296 }"),
        ("0003", "params.p_on", "params: { p_on: 1 }"),
        ("0003", "params.p_size", "params: { p_size: [0, 1.5] }"),
        ("0003", "params.p_size", "params: { p_size: [0, 0, 0] }"),
        ("0003", "params.p_tint", "params: { p_tint: [0, 2, 0] }"),
        ("0003", "params.p_tint", "params: { p_tint: [0, 0] }"),
    ] {
        let error = material_of("m.material.atl", &material(body))
            .and_then(|m| m.resolve(&ty()))
            .unwrap_err();
        assert_eq!(
            refused(&error, "m.material.atl", field),
            format!("ATL-MATERIAL-{code}"),
            "{body}"
        );
    }
    for (field, text) in [
        ("type", "//! atlas material 1\n{}\n"),
        ("type", "//! atlas material 1\n{ type: \"\" }\n"),
        ("the document", "//! atlas material 1\n[1]\n"),
        (
            "the header",
            "//! atlas material 2\n{ type: \"standard\" }\n",
        ),
        ("the header", "//! atlas scene 1\n{ type: \"standard\" }\n"),
        ("the text", "type"),
    ] {
        let error = material_of("m.material.atl", text).unwrap_err();
        assert_eq!(
            refused(&error, "m.material.atl", field),
            "ATL-MATERIAL-0001"
        );
    }
}

#[test]
fn a_bad_type_names_its_field() {
    let ty =
        |body: &str| format!("//! atlas material_type 1\n{{ template: \"project::a\", {body} }}\n");
    let param = |body: &str| {
        ty(&format!(
            "params: [ {{ id: \"p_a\", name: \"a\", {body} }} ]"
        ))
    };
    for (code, field, text) in [
        (
            "0001",
            "template",
            "//! atlas material_type 1\n{}\n".to_owned(),
        ),
        (
            "0002",
            "template",
            "//! atlas material_type 1\n{ template: \"shaders/a.wgsl\" }\n".to_owned(),
        ),
        ("0001", "kind", ty("kind: \"post\"")),
        ("0001", "options", ty("options: 3")),
        ("0001", "passes", ty("passes: []")),
        ("0001", "params", ty("params: 3")),
        ("0001", "params[0]", ty("params: [3]")),
        ("0001", "params[0].kind", param("kind: \"mat4\"")),
        (
            "0001",
            "params[0].kind",
            ty("params: [ { id: \"p_a\", name: \"a\" } ]"),
        ),
        (
            "0001",
            "params[0].name",
            ty("params: [ { id: \"p_a\", kind: \"f32\" } ]"),
        ),
        (
            "0001",
            "params[0].per_instance",
            param("kind: \"f32\", per_instance: true"),
        ),
        (
            "0001",
            "params[0].range",
            param("kind: \"f32\", range: [1, 0]"),
        ),
        (
            "0001",
            "params[0].range",
            param("kind: \"f32\", range: [1]"),
        ),
        (
            "0001",
            "params[0].range",
            param("kind: \"bool\", range: [0, 1]"),
        ),
        (
            "0003",
            "params[0].default",
            param("kind: \"f32\", range: [1, 2], default: 3"),
        ),
        // Without a default it is zero, which must be in the range too.
        (
            "0003",
            "params[0].default",
            param("kind: \"f32\", range: [1, 2]"),
        ),
        (
            "0001",
            "textures[0].role",
            ty("textures: [ { id: \"t_a\", name: \"a\", role: \"gloss\" } ]"),
        ),
        (
            "0001",
            "textures[0].filter",
            ty("textures: [ { id: \"t_a\", name: \"a\", role: \"mask\", filter: \"nearest\" } ]"),
        ),
    ] {
        let error = material_type_of("a.material-type.atl", &text).unwrap_err();
        assert_eq!(
            refused(&error, "a.material-type.atl", field),
            format!("ATL-MATERIAL-{code}"),
            "{text}"
        );
    }
}

#[test]
fn damaged_material_documents_never_panic() {
    let mut read = 0;
    for bytes in mutations(TYPE.as_bytes(), 10_000) {
        if let Ok(ty) = material_type_of("t.atl", &String::from_utf8_lossy(&bytes)) {
            for p in ty.params() {
                assert!(p.default.iter().all(|v| v.is_finite()), "{p:?}");
            }
            read += 1;
        }
    }
    let text =
        material("params: { p_gloss: 1.25, p_size: [0.5, 0.5] }, textures: { t_mask: \"a.png\" }");
    let ty = ty();
    for bytes in mutations(text.as_bytes(), 10_000) {
        let damaged = String::from_utf8_lossy(&bytes);
        if let Ok(values) = material_of("m.atl", &damaged).and_then(|m| m.resolve(&ty)) {
            assert!((0.0..=2.0).contains(&values.params[1][0]), "{damaged}");
            assert_eq!(values.textures.len(), 2);
            read += 1;
        }
    }
    assert!(read > 100, "{read} damaged documents still read");
}

/// A `material` reaches its type, the surface's module, what that imports, and its pictures; what
/// no document names is left out, and a module that is not there is a problem of the export.
#[test]
fn an_export_reaches_every_file_of_a_material() {
    let dir = Scratch::new();
    dir.write("materials/paint.material-type.atl", TYPE);
    dir.write(
        "wet.atl",
        &material("textures: { t_base: \"a.png\", t_mask: \"\" }"),
    );
    dir.write(
        "plain.atl",
        "//! atlas material 1\n{ type: \"standard\" }\n",
    );
    dir.write("a.png", "a picture");
    dir.write(
        "shaders/paint.wgsl",
        "import project::deep::noise;\nimport atlas::surface;\n",
    );
    dir.write("shaders/deep/noise.wgsl", "const N: f32 = 1.0;\n");
    dir.write("shaders/unused.wgsl", "");
    // The accepted shaders are for a check of the project: neither packed nor left over.
    dir.write("shaders/variants.txt", "//! atlas shader_variants 1\n");
    let project = Project::open(dir.path()).unwrap();
    let reach = || {
        let packed = |named: &crate::Named| {
            if named.place == "textures.t_base" {
                Packed::Product(EntryKind::Picture)
            } else {
                Packed::AsIs
            }
        };
        let limits = atlas_format::Limits::default();
        let roots = ["wet.atl", "plain.atl"];
        reach_products(&project, &roots, &[&MaterialRules], &limits, &packed).unwrap()
    };
    let reached = reach();
    assert!(reached.problems.is_empty(), "{:?}", reached.problems);
    let files: Vec<&str> = reached.files.keys().map(ProjectPath::as_str).collect();
    assert_eq!(
        files,
        [
            "materials/paint.material-type.atl",
            "plain.atl",
            "shaders/deep/noise.wgsl",
            "shaders/paint.wgsl",
            "wet.atl",
        ]
    );
    let products: Vec<&str> = reached.products.keys().map(ProjectPath::as_str).collect();
    assert_eq!(products, ["a.png.picture"]);
    let unused: Vec<&str> = reached.unused.iter().map(ProjectPath::as_str).collect();
    assert_eq!(unused, ["shaders/unused.wgsl"]);
    std::fs::remove_file(dir.path().join("shaders/deep/noise.wgsl")).unwrap();
    let problems = reach().problems;
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0]
        .to_string()
        .contains("import project::deep::noise"));
}

/// A flag of a feature, one of three and 2 to 5.
const OPTIONS: &str = "options: [ { id: \"o_moss\", name: \"moss\", kind: \"bool\", feature: \"moss\" },\n    { id: \"o_detail\", name: \"detail\", kind: \"enum\", values: [\"low\", \"mid\", \"high\"], default: \"mid\", rank: 3, cost: 2, mode: \"static\", pinned: true },\n    { id: \"o_layers\", name: \"layers\", kind: \"range\", range: [2, 5], default: 4 } ]";

fn with_options(body: &str) -> atlas_core::Result<MaterialType> {
    let text = format!("//! atlas material_type 1\n{{ template: \"project::paint\", {body} }}\n");
    material_type_of("a.material-type.atl", &text)
}

#[test]
fn a_type_reads_its_options_and_a_material_chooses() {
    let ty = with_options(OPTIONS).unwrap();
    let [moss, detail, layers] = ty.options() else {
        panic!("{:?}", ty.options())
    };
    assert_eq!((&*moss.id, &*moss.name), ("o_moss", "moss"));
    assert_eq!((&moss.kind, moss.mode), (&OptionKind::Bool, DEFAULT_MODE));
    assert_eq!((moss.default, moss.rank, moss.pinned), (0, 0, false));
    assert_eq!(moss.feature.as_deref(), Some("moss"));
    assert_eq!((detail.default, detail.rank, detail.cost), (1, 3, 2));
    assert_eq!((detail.mode, detail.pinned), (OptionMode::Static, true));
    assert_eq!(layers.kind, OptionKind::Range { min: 2, max: 5 });
    assert_eq!(layers.default, 2, "the third choice");
    let said = |body: &str| {
        let values = material_of("m.atl", &material(body)).unwrap().resolve(&ty);
        ty.describe_options(values.unwrap().options)
    };
    assert_eq!(said(""), "o_moss=false,o_detail=mid,o_layers=4");
    let body = "options: { o_layers: 2, o_moss: true, o_detail: \"high\" }";
    assert_eq!(said(body), "o_moss=true,o_detail=high,o_layers=2");
    for (code, field, body) in [
        ("0001", "options", "options: [1]"),
        ("0001", "options.moss", "options: { moss: true }"),
        ("0003", "options.o_moss", "options: { o_moss: 1 }"),
        (
            "0003",
            "options.o_detail",
            "options: { o_detail: \"huge\" }",
        ),
        ("0003", "options.o_detail", "options: { o_detail: 1 }"),
        ("0003", "options.o_layers", "options: { o_layers: 6 }"),
        ("0003", "options.o_layers", "options: { o_layers: 2.5 }"),
    ] {
        let error = material_of("m.atl", &material(body))
            .and_then(|m| m.resolve(&ty))
            .unwrap_err();
        let code = format!("ATL-MATERIAL-{code}");
        assert_eq!(refused(&error, "m.atl", field), code, "{body}");
    }
}

#[test]
fn a_bad_option_names_its_field() {
    for (code, field, body) in [
        ("0001", "kind", ""),
        ("0001", "kind", "kind: \"f32\""),
        ("0001", "values", "kind: \"enum\""),
        ("0001", "values", "kind: \"enum\", values: [1, 2]"),
        ("0001", "values", "kind: \"enum\", values: [\"one\"]"),
        (
            "0001",
            "values",
            "kind: \"bool\", values: [\"on\", \"off\"]",
        ),
        ("0001", "range", "kind: \"range\""),
        ("0001", "range", "kind: \"range\", range: [0, 64]"),
        ("0001", "range", "kind: \"range\", range: [-1, 3]"),
        (
            "0001",
            "range",
            "kind: \"enum\", range: [0, 3], values: [\"a\", \"b\"]",
        ),
        (
            "0003",
            "default",
            "kind: \"range\", range: [1, 3], default: 0",
        ),
        ("0003", "default", "kind: \"bool\", default: \"on\""),
        ("0001", "mode", "kind: \"bool\", mode: \"fast\""),
        ("0001", "rank", "kind: \"bool\", rank: -1"),
        ("0001", "pinned", "kind: \"bool\", pinned: 1"),
        ("0001", "colour", "kind: \"bool\", colour: 1"),
    ] {
        let error = with_options(&format!(
            "options: [ {{ id: \"o_a\", name: \"a\", {body} }} ]"
        ));
        let field = format!("options[0].{field}");
        assert_eq!(
            refused(&error.unwrap_err(), "a.material-type.atl", &field),
            format!("ATL-MATERIAL-{code}"),
            "{body}"
        );
    }
}

/// The project leaves out a feature: a material that turns it on is refused by name; one that
/// says it is off, or says nothing, is as before.
#[test]
fn stripped_feature_used_by_a_material_is_atl_shader_0012() {
    let ty = with_options(OPTIONS).unwrap().stripped(&Features::only([]));
    let resolve = |body: &str| {
        let read = material_of("paint/red.material.atl", &material(body)).unwrap();
        read.resolve(&ty)
    };
    let error = resolve("options: { o_moss: true }").unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-SHADER-0012");
    for said in [
        "paint/red.material.atl",
        "o_moss",
        "`moss`",
        "render.shader.features",
    ] {
        assert!(error.to_string().contains(said), "{error}");
    }
    let bits = resolve("").unwrap().options;
    assert_eq!(ty.describe_options(bits), "o_detail=mid,o_layers=4");
    assert_eq!(resolve("options: { o_moss: false }").unwrap().options, bits);
    // A value that never fitted is still the material's fault.
    let error = resolve("options: { o_moss: 3 }").unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-MATERIAL-0003");
}
