//! The declarations generated for a material type: the block against the declared parameters, the
//! accessors, the bindings of the textures, the bytes, and what a type or its template may not be.

#![expect(clippy::float_cmp, reason = "the values are packed and read exactly")]

use proptest::prelude::*;

use crate::{
    compose_material, reflect, validate, Binding, BindingKind, Library, MaterialType, Param,
    ParamKind, TextureRole, TextureSlot, MATERIAL_BLOCK,
};

/// A stand-in for the engine's template: it calls the hook.
const ENGINE: &str = "struct SurfaceInput { uv: vec2<f32> };\nstruct SurfaceOutput { colour: vec4<f32> };\n@group(0) @binding(1) var albedo_texture: texture_2d<f32>;\n@group(0) @binding(2) var albedo_sampler: sampler;\n@fragment\nfn fs() -> @location(0) vec4<f32> {\n    var input: SurfaceInput;\n    return surface(input).colour;\n}\n";
const PLAIN: &str =
    "fn surface(input: SurfaceInput) -> SurfaceOutput {\n    var out: SurfaceOutput;\n    return out;\n}\n";

fn library(template: &str) -> Library {
    let mut library = Library::new();
    library.add("engine::lit", "lit.wgsl", ENGINE);
    library.add("project::rock", "shaders/rock.wgsl", template);
    library
}

fn param(name: &str, kind: ParamKind) -> Param {
    Param {
        id: format!("p_{name}"),
        name: name.to_owned(),
        kind,
        colour: false,
        default: [0.0; 4],
        range: None,
    }
}

fn slot(name: &str, role: TextureRole) -> TextureSlot {
    TextureSlot {
        id: format!("t_{name}"),
        name: name.to_owned(),
        role,
    }
}

fn ty(params: Vec<Param>, textures: Vec<TextureSlot>) -> MaterialType {
    MaterialType::new("rock.material-type.atl", "project::rock", params, textures).unwrap()
}

const KINDS: [ParamKind; 7] = [
    ParamKind::F32,
    ParamKind::I32,
    ParamKind::U32,
    ParamKind::Bool,
    ParamKind::Vec2,
    ParamKind::Vec3,
    ParamKind::Vec4,
];

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Every declared parameter is a member of the block, at the offset the bytes are written
    /// at, and has an accessor a surface can call; every slot has its two bindings.
    #[test]
    fn generated_params_match_the_declared_list(
        kinds in proptest::collection::vec(0_usize..7, 0..24),
        slots in 0_usize..=8,
    ) {
        // Names that are words of the language still work: they are never used bare.
        let words = ["loop", "struct", "fn", "var", "self"];
        let params: Vec<Param> = kinds
            .iter()
            .enumerate()
            .map(|(i, k)| param(words.get(i).map_or(&format!("v{i}"), |w| w), KINDS[*k]))
            .collect();
        let roles = [TextureRole::BaseColor, TextureRole::Normal, TextureRole::Mask];
        let textures: Vec<TextureSlot> =
            (0..slots).map(|i| slot(&format!("s{i}"), roles[i % 3])).collect();
        let calls: String = params
            .iter()
            .map(|p| format!("    let a_{0} = params_{0}();\n", p.name))
            .chain(textures.iter().map(|s| {
                format!("    out.colour += sample_{0}(input.uv);\n    if (has_{0}()) {{ out.colour.x = 0.0; }}\n", s.name)
            }))
            .collect();
        let template = format!("fn surface(input: SurfaceInput) -> SurfaceOutput {{\n    var out: SurfaceOutput;\n{calls}    return out;\n}}\n");
        let ty = ty(params.clone(), textures.clone());
        let composed = compose_material(&library(&template), "engine::lit", &ty).unwrap();
        validate(&composed).unwrap();
        let shader = reflect(&composed).unwrap();
        let layout = ty.layout();
        if params.is_empty() && textures.is_empty() {
            prop_assert!(layout.fields().is_empty());
            return Ok(());
        }
        layout.check(&shader, MATERIAL_BLOCK).unwrap();
        // The parameters in their order, then which textures are bound.
        prop_assert_eq!(layout.fields().len(), params.len() + 1);
        for (field, p) in layout.fields().iter().zip(&params) {
            prop_assert_eq!(field.kind, p.kind);
            prop_assert!(field.name.ends_with(&p.name), "{}", field.name);
        }
        for index in 0..textures.len() {
            let at = ty.texture_binding(index);
            let kind = |at: Binding| shader.bindings().iter().find(|b| b.at == at).map(|b| b.kind);
            prop_assert_eq!(kind(at), Some(BindingKind::Texture));
            let sampler = Binding::new(at.group, at.binding + 1);
            prop_assert_eq!(kind(sampler), Some(BindingKind::Sampler));
        }
    }
}

#[test]
fn the_first_base_colour_slot_is_where_an_item_s_texture_goes() {
    let ty = ty(
        Vec::new(),
        vec![
            slot("bumps", TextureRole::Normal),
            slot("moss", TextureRole::BaseColor),
            slot("rock", TextureRole::BaseColor),
            slot("a", TextureRole::Mask),
            slot("b", TextureRole::Mask),
            slot("c", TextureRole::Mask),
        ],
    );
    assert_eq!(ty.base_slot(), Some(1));
    let at: Vec<u32> = (0..6).map(|i| ty.texture_binding(i).binding).collect();
    // 14 is the contact shadows' depth, so the pairs go past it.
    assert_eq!(at, [6, 1, 8, 10, 12, 15]);
}

#[test]
fn the_bytes_of_a_material_follow_the_layout() {
    let ty = ty(
        vec![
            param("a", ParamKind::F32),
            param("dir", ParamKind::Vec3),
            param("count", ParamKind::I32),
            param("on", ParamKind::Bool),
            param("bits", ParamKind::U32),
        ],
        vec![
            slot("x", TextureRole::Mask),
            slot("y", TextureRole::Mask),
            slot("z", TextureRole::Mask),
        ],
    );
    let values = [
        [1.5, 9.0, 9.0, 9.0],
        [1.0, 2.0, 3.0, 9.0],
        [-7.0, 0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0, 0.0],
        [4_294_967_295.0, 0.0, 0.0, 0.0],
    ];
    let block = ty.block(&values, &[true, false, true], 0);
    assert_eq!(block.len(), ty.layout().size() as usize);
    let word = |at: usize| <[u8; 4]>::try_from(&block[at..at + 4]).unwrap();
    assert_eq!(f32::from_ne_bytes(word(0)), 1.5);
    assert_eq!(word(4), [0; 4], "the hole before the vec3");
    for (i, v) in [1.0_f32, 2.0, 3.0].into_iter().enumerate() {
        assert_eq!(f32::from_ne_bytes(word(16 + 4 * i)), v);
    }
    assert_eq!(i32::from_ne_bytes(word(28)), -7);
    assert_eq!(u32::from_ne_bytes(word(32)), 1);
    assert_eq!(u32::from_ne_bytes(word(36)), u32::MAX);
    assert_eq!(u32::from_ne_bytes(word(40)), 0b101, "the bound textures");
}

#[test]
fn a_type_that_cannot_be_generated_is_atl_material_0001() {
    let new = |params, textures| {
        MaterialType::new("rock.atl", "project::rock", params, textures).map(|_| ())
    };
    let f = |name: &str| param(name, ParamKind::F32);
    let many: Vec<Param> = (0..65).map(|i| f(&format!("v{i}"))).collect();
    let mask = |name: &str| slot(name, TextureRole::Mask);
    let mut same_id = f("b");
    same_id.id = "p_a".into();
    let mut same_name = f("a");
    same_name.id = "p_b".into();
    let mut same_slot = mask("a");
    same_slot.id = "t_b".into();
    for (field, made) in [
        ("params[1].name", new(vec![f("a"), same_name], vec![])),
        ("params[1].id", new(vec![f("a"), same_id], vec![])),
        ("params[0].name", new(vec![f("Tint")], vec![])),
        ("params[0].name", new(vec![f("")], vec![])),
        ("params[0].name", new(vec![f("1a")], vec![])),
        ("params[0].name", new(vec![f("a b")], vec![])),
        ("params", new(many, vec![])),
        ("textures[1].name", new(vec![], vec![mask("a"), same_slot])),
        (
            "textures",
            new(vec![], (0..9).map(|i| mask(&format!("s{i}"))).collect()),
        ),
    ] {
        let error = made.unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-MATERIAL-0001", "{field}");
        assert!(error.to_string().contains(&format!("({field})")), "{error}");
        assert!(error.to_string().contains("rock.atl"), "{error}");
        let place = error.to_diagnostic().location.unwrap().file;
        assert!(place.ends_with("rock.atl"), "{place}");
    }
    new((0..64).map(|i| f(&format!("v{i}"))).collect(), vec![]).unwrap();
    new(vec![], (0..8).map(|i| mask(&format!("s{i}"))).collect()).unwrap();
}

#[test]
fn a_template_without_the_hook_or_without_a_file_says_so_at_its_place() {
    let ty = ty(Vec::new(), Vec::new());
    // A name in a comment, in another name or as a call is not the function.
    let text = "// fn surface(\n/* fn surface( */\nfn surface_b() {}\nfn other() { surface(); }\n";
    let error = compose_material(&library(text), "engine::lit", &ty).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-SHADER-0003");
    let at = error.to_diagnostic().location.unwrap();
    assert_eq!((at.file.as_str(), at.line), ("shaders/rock.wgsl", 1));

    let mut nothing = Library::new();
    nothing.add("engine::lit", "lit.wgsl", ENGINE);
    let error = compose_material(&nothing, "engine::lit", &ty).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-SHADER-0001");
    assert!(error.to_string().contains("project::rock"), "{error}");
    let at = error.to_diagnostic().location.unwrap();
    assert_eq!(at.file, "rock.material-type.atl");
    // The hook written over two lines is found.
    let spaced = PLAIN.replace("fn surface(", "fn\n  surface (");
    compose_material(&library(&spaced), "engine::lit", &ty).unwrap();
}

#[test]
fn the_pictures_of_light_are_colour_and_the_others_data() {
    let colour = TextureRole::NAMES.map(|(name, role)| (name, role.is_colour()));
    let expected = [
        ("base_color", true),
        ("normal", false),
        ("orm", false),
        ("emissive", true),
        ("mask", false),
    ];
    assert_eq!(colour, expected);
}
