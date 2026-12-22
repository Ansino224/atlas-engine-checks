//! The options of a material type: the word of its choices, what a type refuses, how each mode is
//! in the shader, and what a project's features leave of a type.

use std::collections::BTreeSet;

use crate::{
    compose_material, compose_variant, reflect, validate, Budget, Features, Library, MaterialType,
    OptionKind, OptionMode, Param, ParamKind, ShaderOption, MATERIAL_BLOCK,
};

const ENGINE: &str = "struct SurfaceInput { uv: vec2<f32> };\nstruct SurfaceOutput { colour: vec4<f32> };\n@fragment\nfn fs() -> @location(0) vec4<f32> {\n    var input: SurfaceInput;\n    return surface(input).colour;\n}\n";
/// A surface that reads its options in both ways.
const ROCK: &str = "fn surface(input: SurfaceInput) -> SurfaceOutput {\n    var out: SurfaceOutput;\n    @if(moss) {\n        out.colour.g = 1.0;\n    }\n    @if(!moss && quality_high) {\n        out.colour.r = 1.0;\n    }\n    if (option_quality() == OPTION_QUALITY_LOW) {\n        out.colour.b = 0.5;\n    }\n    for (var i = 0u; i < option_layers(); i = i + 1u) {\n        out.colour.a += 0.1;\n    }\n    return out;\n}\n";

pub(crate) fn option(name: &str, kind: OptionKind) -> ShaderOption {
    ShaderOption {
        id: format!("o_{name}"),
        name: name.to_owned(),
        kind,
        default: 0,
        rank: 0,
        cost: 0,
        mode: OptionMode::Specialize,
        pinned: false,
        feature: None,
    }
}

pub(crate) fn rock(options: Vec<ShaderOption>) -> MaterialType {
    let params = vec![Param {
        id: "p_tint".into(),
        name: "tint".into(),
        kind: ParamKind::F32,
        colour: false,
        default: [0.0; 4],
        range: None,
    }];
    MaterialType::new("rock.material-type.atl", "project::rock", params, vec![])
        .and_then(|ty| ty.with_options(options))
        .unwrap()
}

fn quality() -> OptionKind {
    OptionKind::Enum(["low", "mid", "high"].map(str::to_owned).to_vec())
}

/// A flag, one of three and 2 to 5.
fn three() -> Vec<ShaderOption> {
    vec![
        option("moss", OptionKind::Bool),
        ShaderOption {
            default: 2,
            ..option("quality", quality())
        },
        option("layers", OptionKind::Range { min: 2, max: 5 }),
    ]
}

fn library() -> Library {
    let mut library = Library::new();
    library.add("engine::lit", "lit.wgsl", ENGINE);
    library.add("project::rock", "shaders/rock.wgsl", ROCK);
    library
}

#[test]
fn the_choices_of_a_material_are_one_word_and_its_text() {
    let ty = rock(three());
    assert_eq!(ty.option_bits(&[]), 4, "the defaults");
    let bits = ty.option_bits(&[1, 1, 3]);
    assert_eq!(bits, 1 + (1 << 1) + (3 << 3));
    assert_eq!([0, 1, 2].map(|i| ty.choice(i, bits)), [1, 1, 3]);
    let text = "o_moss=true,o_quality=mid,o_layers=5";
    assert_eq!(ty.describe_options(bits), text);
    assert_eq!(ty.read_options(text), Some(bits));
    for other in [
        "",
        "-",
        "o_moss=true",
        "o_moss=true,o_quality=mid,o_layers=6",
        "o_moss=true,o_quality=mid,o_layers=5,o_more=1",
        "o_quality=mid,o_moss=true,o_layers=5",
    ] {
        assert_eq!(ty.read_options(other), None, "{other}");
    }
    let plain = rock(Vec::new());
    assert_eq!(plain.describe_options(0), "-");
    assert_eq!(plain.read_options("-"), Some(0));
    // The word is in the block, after which textures are bound.
    let block = ty.block(&[[2.0; 4]], &[], bits);
    assert_eq!(block[8..12], bits.to_ne_bytes());
    assert_eq!(plain.block(&[[2.0; 4]], &[], 0).len(), 8, "none for none");
}

#[test]
fn a_type_with_bad_options_is_atl_material_0001() {
    let refused = |options: Vec<ShaderOption>, field: &str| {
        let ty = MaterialType::new("rock.atl", "project::rock", vec![], vec![]).unwrap();
        let error = ty.with_options(options).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-MATERIAL-0001", "{field}");
        assert!(error.to_string().contains(&format!("({field})")), "{error}");
    };
    let flag = || option("moss", OptionKind::Bool);
    refused(vec![flag(), flag()], "options[1].id");
    refused(vec![option("Moss", OptionKind::Bool)], "options[0].name");
    refused(vec![option("true", OptionKind::Bool)], "options[0].name");
    let names = |n: usize| OptionKind::Enum((0..n).map(|i| format!("v{i}")).collect());
    refused(vec![option("q", names(1))], "options[0].values");
    refused(vec![option("q", names(65))], "options[0].values");
    let twice = OptionKind::Enum(vec!["a".into(), "a".into()]);
    refused(vec![option("q", twice)], "options[0].values");
    let range = |min, max| OptionKind::Range { min, max };
    refused(vec![option("n", range(3, 3))], "options[0].range");
    refused(vec![option("n", range(5, 3))], "options[0].range");
    refused(vec![option("n", range(0, u32::MAX))], "options[0].range");
    let default = ShaderOption {
        default: 2,
        ..flag()
    };
    refused(vec![default], "options[0].default");
    // `quality_high` is a choice of one and the name of the other.
    let clash = vec![
        option("quality", quality()),
        option("quality_high", OptionKind::Bool),
    ];
    refused(clash, "options[1].name");
    let many = |n: usize| (0..n).map(|i| option(&format!("o{i}"), OptionKind::Bool));
    refused(many(33).collect(), "options");
    let ty = rock(many(32).collect());
    assert_eq!(ty.option_bits(&[1; 32]), u32::MAX);
    assert_eq!(ty.choice(31, 1 << 31), 1);
}

#[test]
fn every_mode_of_an_option_validates_and_reads_its_choice() {
    use OptionMode::{Dynamic, Specialize, Static};
    let ty = rock(three());
    let library = library();
    let words: Vec<u32> = (0..2)
        .flat_map(|m| (0..3).flat_map(move |q| (0..4).map(move |l| [m, q, l])))
        .map(|choices| ty.option_bits(&choices))
        .collect();
    for modes in [
        [Static; 3],
        [Specialize; 3],
        [Dynamic; 3],
        [Static, Specialize, Dynamic],
        [Dynamic, Static, Specialize],
        [Specialize, Dynamic, Static],
    ] {
        let text_bits = ty.mode_mask(&modes, &[Static]);
        let mut texts = BTreeSet::new();
        for bits in &words {
            let composed = compose_variant(&library, "engine::lit", &ty, (&modes, *bits)).unwrap();
            validate(&composed).unwrap();
            texts.insert(composed.text().to_owned());
            let shader = reflect(&composed).unwrap();
            ty.layout().check(&shader, MATERIAL_BLOCK).unwrap();
            // The constants a pipeline gives are the ones the shader has.
            let said = ty.option_constants(&modes, *bits);
            let mut names: Vec<&str> = said.iter().map(|(name, _)| name.as_str()).collect();
            let mut there: Vec<&str> = shader.overrides().iter().map(|o| o.name.as_str()).collect();
            names.sort_unstable();
            there.sort_unstable();
            assert_eq!(names, there, "{modes:?}");
        }
        let expected: BTreeSet<u32> = words.iter().map(|bits| bits & text_bits).collect();
        assert_eq!(texts.len(), expected.len(), "{modes:?}: a text per choice");
    }
    let bits = ty.option_bits(&[1, 1, 3]);
    let constants = ty.option_constants(&[Specialize; 3], bits);
    let expected = [
        ("chosen_moss", 1.0),
        ("chosen_quality", 1.0),
        ("chosen_layers", 5.0),
    ]
    .map(|(name, value)| (name.to_owned(), value));
    assert_eq!(constants, expected);
}

#[test]
fn a_static_choice_is_text_that_is_there_or_not() {
    let ty = rock(three());
    let text = |choices: &[u32]| {
        let modes = [OptionMode::Static; 3];
        let bits = ty.option_bits(choices);
        let composed = compose_variant(&library(), "engine::lit", &ty, (&modes, bits)).unwrap();
        composed.text().to_owned()
    };
    let (on, off) = (text(&[1, 0, 0]), text(&[0, 0, 0]));
    assert!(on.contains("out.colour.g = 1.0") && !off.contains("out.colour.g = 1.0"));
    assert!(!on.contains("out.colour.r = 1.0") && text(&[0, 2, 0]).contains("out.colour.r = 1.0"));
    assert!(text(&[0, 0, 3]).contains("fn option_layers() -> u32 { return 5u; }"));
    // The root variant has all of it, as branches on the material's block.
    let root = compose_material(&library(), "engine::lit", &ty).unwrap();
    assert!(root.text().contains("if (option_moss()) {"));
    let both = "if ((!(option_moss()) && option_quality() == 2u)) {";
    assert!(root.text().contains(both), "{}", root.text());
    assert!(root
        .text()
        .contains("material_block.option_bits >> 1u) & 3u"));
    let named: Vec<&str> = root.named_options().iter().map(String::as_str).collect();
    assert_eq!(named, ["moss", "quality_high"]);
}

#[test]
fn stripped_feature_removes_its_option_from_the_key() {
    let mut options = three();
    options[0].feature = Some("moss_growth".into());
    let ty = rock(options);
    let every = ty.clone().stripped(&Features::default());
    assert_eq!(every, ty, "a project that says nothing keeps all");
    let allowed = ty
        .clone()
        .stripped(&Features::only(["moss_growth".to_owned()]));
    assert_eq!(allowed, ty);
    let less = ty.clone().stripped(&Features::only([]));
    assert_eq!(less.options().len(), 2);
    assert_eq!(less.left_out()[0].id, "o_moss");
    // Its bit is gone from the word, so from the key of every pipeline.
    assert_eq!(
        ty.mode_mask(&ty.option_modes(), &[OptionMode::Specialize]),
        0b1_1111
    );
    let mask = less.mode_mask(&less.option_modes(), &[OptionMode::Specialize]);
    assert_eq!(mask, 0b1111);
    let all: BTreeSet<u32> = (0..4)
        .map(|i| ty.option_bits(&[i & 1, i >> 1, 0]))
        .collect();
    let used: BTreeSet<u32> = (0..4).map(|i| less.option_bits(&[i >> 1, 0])).collect();
    let budget = Budget::default();
    assert_eq!(ty.plan_variants(&all, 6, budget).unwrap().variants.len(), 4);
    let left = less.plan_variants(&used, 6, budget).unwrap();
    assert_eq!(left.variants.len(), 2);
    // Its code is compiled out, and what the surface reads of it is off.
    let root = compose_material(&library(), "engine::lit", &less).unwrap();
    validate(&root).unwrap();
    assert!(!root.text().contains("out.colour.g = 1.0"));
    assert!(root
        .text()
        .contains("fn option_moss() -> bool { return false; }"));
    assert!(!root.text().contains("chosen_moss"));
}

#[test]
fn a_type_without_options_has_none_in_its_shader() {
    let with = rock(three());
    let without = rock(Vec::new());
    let plain = "fn surface(input: SurfaceInput) -> SurfaceOutput {\n    var out: SurfaceOutput;\n    return out;\n}\n";
    let mut library = library();
    library.add("project::rock", "shaders/rock.wgsl", plain);
    let text = |ty: &MaterialType| {
        let composed = compose_material(&library, "engine::lit", ty).unwrap();
        composed.text().to_owned()
    };
    assert!(!text(&without).contains("option_"));
    assert!(text(&with).contains("option_"));
    let used = BTreeSet::from([with.option_bits(&[])]);
    let made = with.plan_variants(&used, 6, Budget::default()).unwrap();
    assert_eq!((made.modules.len(), made.pipelines()), (1, 6));
}
