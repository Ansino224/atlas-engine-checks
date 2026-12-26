use std::fmt::Write as _;

use proptest::prelude::*;

use crate::errors;
use crate::{reflect, Binding, Library, Options, ParamKind, ParamLayout, Reflection};

const KINDS: [ParamKind; 7] = [
    ParamKind::F32,
    ParamKind::I32,
    ParamKind::U32,
    ParamKind::Bool,
    ParamKind::Vec2,
    ParamKind::Vec3,
    ParamKind::Vec4,
];

fn wgsl(kind: ParamKind) -> &'static str {
    match kind {
        ParamKind::F32 => "f32",
        ParamKind::I32 => "i32",
        // A uniform block cannot hold a `bool`: the shader reads it as a `u32`.
        ParamKind::U32 | ParamKind::Bool => "u32",
        ParamKind::Vec2 => "vec2<f32>",
        ParamKind::Vec3 => "vec3<f32>",
        ParamKind::Vec4 => "vec4<f32>",
    }
}

/// The struct of the parameters as a shader declares it, one member a line from line 2.
fn declared(params: &[(String, ParamKind)]) -> String {
    let mut text = String::from("struct MaterialParams {\n");
    for (name, kind) in params {
        let _ = writeln!(text, "    {name}: {},", wgsl(*kind));
    }
    text.push_str("}\n");
    text
}

fn reflected(text: &str) -> Reflection {
    let mut library = Library::new();
    library.add("t::root", "rock.wgsl", text);
    reflect(&library.compose("t::root", &Options::new()).unwrap()).unwrap()
}

fn with_uniform(declaration: &str) -> Reflection {
    reflected(&format!(
        "{declaration}@group(1) @binding(0) var<uniform> params: MaterialParams;\n"
    ))
}

const AT: Binding = Binding::new(1, 0);

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// The layout computed in Rust is the one `naga` computes, member by member, whatever the
    /// parameters and their order, in a uniform block and as the element of a storage buffer.
    #[test]
    fn param_layout_matches_naga_for_random_param_lists(
        picks in proptest::collection::vec(0..KINDS.len(), 1..24)
    ) {
        let params: Vec<(String, ParamKind)> = picks
            .iter()
            .enumerate()
            .map(|(i, &k)| (format!("p{i}"), KINDS[k]))
            .collect();
        let layout = ParamLayout::new(&params);
        let uniform = with_uniform(&declared(&params));
        prop_assert!(layout.check(&uniform, AT).is_ok());
        let block = uniform.bindings()[0].block.clone().unwrap();
        prop_assert_eq!(block.size, layout.size());
        let offsets: Vec<u32> = block.members.iter().map(|m| m.offset).collect();
        let ours: Vec<u32> = layout.fields().iter().map(|f| f.offset).collect();
        prop_assert_eq!(offsets, ours);
        let storage = reflected(&format!(
            "{}@group(1) @binding(0) var<storage, read> params: array<MaterialParams>;\n",
            declared(&params)
        ));
        prop_assert!(layout.check(&storage, AT).is_ok());
    }
}

fn params(list: &[(&str, ParamKind)]) -> Vec<(String, ParamKind)> {
    list.iter().map(|(n, k)| ((*n).to_owned(), *k)).collect()
}

fn offsets(list: &[(&str, ParamKind)]) -> (Vec<u32>, u32) {
    let layout = ParamLayout::new(&params(list));
    (
        layout.fields().iter().map(|f| f.offset).collect(),
        layout.size(),
    )
}

#[test]
fn vec3_padding_follows_the_uniform_rules() {
    use ParamKind::{Bool, Vec2, Vec3, F32};
    // A scalar fills the hole after a vec3; a second vec3 starts at the next 16 bytes.
    assert_eq!(offsets(&[("a", Vec3), ("b", F32)]), (vec![0, 12], 16));
    assert_eq!(offsets(&[("a", F32), ("b", Vec3)]), (vec![0, 16], 32));
    assert_eq!(offsets(&[("a", Vec3), ("b", Vec3)]), (vec![0, 16], 32));
    assert_eq!(offsets(&[("a", Vec3), ("b", Vec2)]), (vec![0, 16], 32));
    assert_eq!(
        offsets(&[("a", F32), ("b", Vec2), ("c", Bool)]),
        (vec![0, 8, 16], 24)
    );
    assert_eq!(offsets(&[]), (vec![], 0));
}

/// The message and line of the layout error of `declaration`.
fn difference(declaration: &str, list: &[(&str, ParamKind)]) -> (String, u32) {
    let error = ParamLayout::new(&params(list))
        .check(&with_uniform(declaration), AT)
        .unwrap_err();
    assert_eq!(error.code(), errors::LAYOUT.code);
    let d = error.to_diagnostic();
    let at = d.location.clone().unwrap();
    assert_eq!(at.file, "rock.wgsl");
    (d.message, at.line)
}

#[test]
fn a_padding_mistake_in_a_type_is_atl_shader_0004() {
    use ParamKind::{Vec3, F32};
    let list = [("tint", Vec3), ("wetness", F32)];
    // The author padded the vec3 by hand: the wetness the engine writes at 12 is read at 16.
    let (message, line) = difference(
        "struct MaterialParams {\n    tint: vec3<f32>,\n    @align(16) wetness: f32,\n}\n",
        &list,
    );
    assert!(message.contains("`wetness`"), "{message}");
    assert!(
        message.contains("12") && message.contains("16"),
        "{message}"
    );
    assert_eq!(line, 5, "the line of the variable: {message}");
}

#[test]
fn every_other_difference_of_a_block_is_atl_shader_0004() {
    use ParamKind::{Bool, Vec3, F32, I32};
    let list = [("tint", Vec3), ("wetness", F32)];
    let block = |members: &str| format!("struct MaterialParams {{ {members} }}\n");
    // A padding member nobody declared, a parameter too many or too few, another order or type.
    let pad = difference(&block("tint: vec3<f32>, pad: f32, wetness: f32"), &list).0;
    assert!(pad.contains("`pad`"), "{pad}");
    let missing = difference(&block("tint: vec3<f32>"), &list).0;
    assert!(missing.contains("`wetness`"), "{missing}");
    let extra = difference(&block("tint: vec3<f32>, wetness: f32, more: f32"), &list).0;
    assert!(extra.contains("`more`"), "{extra}");
    let kind = difference(&block("tint: vec3<f32>, wetness: i32"), &list).0;
    assert!(kind.contains("i32") && kind.contains("f32"), "{kind}");
    // The same members over a longer block: the next material of a buffer would be misread.
    let size = difference(&block("tint: vec3<f32>, @size(20) wetness: f32"), &list).0;
    assert!(size.contains("32") && size.contains("16"), "{size}");
    // A bool parameter is a u32 in the block and nothing else.
    let flag = difference(&block("a: i32"), &[("a", Bool)]).0;
    assert!(flag.contains("u32"), "{flag}");
    let _ = difference(&block("a: f32"), &[("a", I32)]);
}

#[test]
fn a_binding_without_a_block_is_atl_shader_0004() {
    let layout = ParamLayout::new(&params(&[("a", ParamKind::F32)]));
    let texture = reflected("@group(1) @binding(0) var picture: texture_2d<f32>;\n");
    let nothing = reflected("const A: f32 = 1.0;\n");
    for reflection in [texture, nothing] {
        let error = layout.check(&reflection, AT).unwrap_err();
        assert_eq!(error.code(), errors::LAYOUT.code);
        assert_eq!(error.to_diagnostic().location.unwrap().file, "rock.wgsl");
    }
}
