use crate::errors;
use crate::{
    reflect, Binding, BindingKind, Composed, Library, Options, PassContract, Reflection, Stage,
    ValueKind,
};

/// A material pass over two files: the contract's blocks in the common module, the entry points
/// in the root module.
const COMMON: &str = "struct Frame {\n    view: mat4x4<f32>,\n    tint: vec3<f32>,\n    time: f32,\n}\n@group(0) @binding(0) var<uniform> frame: Frame;\n@group(1) @binding(1) var picture: texture_2d<f32>;\n@group(1) @binding(2) var pick: sampler;\n";

const ROOT: &str = "import t::common;\n\n@vertex\nfn vs(@location(0) at: vec3<f32>) -> @builtin(position) vec4<f32> {\n    return frame.view * vec4<f32>(at, 1.0);\n}\n@fragment\nfn fs() -> @location(0) vec4<f32> {\n    return textureSample(picture, pick, vec2<f32>(0.5)) * frame.time;\n}\n";

fn composed(root: &str) -> Composed {
    let mut library = Library::new();
    library.add("t::common", "src/common.wgsl", COMMON);
    library.add("t::root", "src/root.wgsl", root);
    library.compose("t::root", &Options::new()).unwrap()
}

fn reflected(root: &str) -> Reflection {
    reflect(&composed(root)).unwrap()
}

/// What the shader of [`ROOT`] is built against.
fn contract() -> PassContract {
    PassContract {
        name: "forward".into(),
        entry_points: vec![(Stage::Vertex, "vs".into()), (Stage::Fragment, "fs".into())],
        bindings: vec![
            (Binding::new(0, 0), BindingKind::Uniform),
            (Binding::new(1, 0), BindingKind::Uniform),
            (Binding::new(1, 1), BindingKind::Texture),
            (Binding::new(1, 2), BindingKind::Sampler),
        ],
    }
}

/// The message and place of the contract error of `root`.
fn mismatch(root: &str, contract: &PassContract) -> (String, String, u32) {
    let error = reflected(root).check_contract(contract).unwrap_err();
    assert_eq!(error.code(), errors::CONTRACT.code);
    let d = error.to_diagnostic();
    let at = d.location.clone().unwrap();
    (d.message, at.file, at.line)
}

#[test]
fn bindings_and_entry_points_are_reflected() {
    let r = reflected(ROOT);
    let bindings: Vec<_> = r
        .bindings()
        .iter()
        .map(|b| (b.at, b.name.as_str(), b.kind, b.origin.line))
        .collect();
    assert_eq!(
        bindings,
        [
            (Binding::new(0, 0), "frame", BindingKind::Uniform, 6),
            (Binding::new(1, 1), "picture", BindingKind::Texture, 7),
            (Binding::new(1, 2), "pick", BindingKind::Sampler, 8),
        ]
    );
    assert!(r
        .bindings()
        .iter()
        .all(|b| b.origin.file == "src/common.wgsl"));
    let entries: Vec<_> = r
        .entry_points()
        .iter()
        .map(|e| (e.stage, e.name.as_str(), e.uses.clone()))
        .collect();
    assert_eq!(
        entries,
        [
            (Stage::Vertex, "vs", vec![Binding::new(0, 0)]),
            (
                Stage::Fragment,
                "fs",
                vec![Binding::new(0, 0), Binding::new(1, 1), Binding::new(1, 2)]
            ),
        ]
    );
}

#[test]
fn uniform_struct_layouts_are_reflected() {
    let r = reflected(ROOT);
    let block = r.bindings()[0].block.clone().unwrap();
    assert_eq!((block.name.as_str(), block.size), ("Frame", 80));
    let members: Vec<_> = block
        .members
        .iter()
        .map(|m| (m.name.as_str(), m.kind, m.offset))
        .collect();
    assert_eq!(
        members,
        [
            ("view", ValueKind::Other, 0),
            ("tint", ValueKind::Vec3, 64),
            ("time", ValueKind::F32, 76),
        ]
    );
    assert!(r.bindings()[1].block.is_none());
}

#[test]
fn storage_buffers_say_whether_the_shader_writes_them() {
    let r = reflected("struct Item { value: f32, count: u32 }\n@group(0) @binding(0) var<storage, read> source: array<Item>;\n@group(0) @binding(1) var<storage, read_write> target_items: array<Item>;\n@group(0) @binding(2) var picture: texture_storage_2d<rgba8unorm, write>;\n@compute @workgroup_size(1)\nfn cs() {\n    target_items[0] = source[0];\n    textureStore(picture, vec2<i32>(0), vec4<f32>(0.0));\n}\n");
    let kinds: Vec<_> = r.bindings().iter().map(|b| b.kind).collect();
    assert_eq!(
        kinds,
        [
            BindingKind::Storage,
            BindingKind::StorageWritable,
            BindingKind::StorageTexture
        ]
    );
    // The block of an array is its element: what one material of a material buffer holds.
    let block = r.bindings()[0].block.clone().unwrap();
    assert_eq!((block.name.as_str(), block.size), ("Item", 8));
    assert_eq!(r.entry_points()[0].stage, Stage::Compute);
}

#[test]
fn override_constants_are_reflected_with_ids() {
    let r = reflected("@id(7) override o_moss: bool = false;\noverride layers: u32;\n@id(2) override scale: f32 = 2.0;\n@fragment\nfn fs() -> @location(0) vec4<f32> {\n    if (o_moss) { return vec4<f32>(scale); }\n    return vec4<f32>(f32(layers));\n}\n");
    let overrides: Vec<_> = r
        .overrides()
        .iter()
        .map(|o| (o.name.as_str(), o.id, o.kind, o.has_default, o.origin.line))
        .collect();
    assert_eq!(
        overrides,
        [
            ("o_moss", Some(7), ValueKind::Bool, true, 1),
            ("layers", None, ValueKind::U32, false, 2),
            ("scale", Some(2), ValueKind::F32, true, 3),
        ]
    );
}

#[test]
fn a_shader_that_does_not_validate_is_not_reflected() {
    let error = reflect(&composed("fn f() -> f32 {\n    return nowhere;\n}\n")).unwrap_err();
    assert_eq!(error.code(), errors::INVALID.code);
}

#[test]
fn a_shader_that_satisfies_its_pass_passes() {
    // Group 1 binding 0 is in the contract and not in the shader: a pass offers, a shader takes.
    reflected(ROOT).check_contract(&contract()).unwrap();
}

#[test]
fn pass_contract_mismatch_is_atl_shader_0003() {
    // A missing entry point, and one under the right name in the wrong stage.
    let (message, file, _) = mismatch(&ROOT.replace("fn fs(", "fn shade("), &contract());
    assert!(message.contains("`fs`"), "{message}");
    assert!(message.contains("forward"), "{message}");
    assert_eq!(file, "src/root.wgsl");
    let mut swapped = contract();
    swapped.entry_points[1].0 = Stage::Compute;
    assert!(mismatch(ROOT, &swapped).0.contains("compute"));

    // A binding the pass does not offer, at the line that declares it.
    let mut fewer = contract();
    fewer.bindings.remove(2);
    let (message, file, line) = mismatch(ROOT, &fewer);
    assert!(message.contains("`picture`"), "{message}");
    assert_eq!((file.as_str(), line), ("src/common.wgsl", 7));

    // A binding of another kind.
    let mut other = contract();
    other.bindings[3].1 = BindingKind::Texture;
    let (message, _, line) = mismatch(ROOT, &other);
    assert!(message.contains("`pick`"), "{message}");
    assert!(message.contains("sampler"), "{message}");
    assert_eq!(line, 8);
}

#[test]
fn a_binding_no_entry_point_of_the_pass_uses_is_not_checked() {
    // The depth pass of the same module needs neither the picture nor its sampler.
    let depth = PassContract {
        name: "depth".into(),
        entry_points: vec![(Stage::Vertex, "vs".into())],
        bindings: vec![(Binding::new(0, 0), BindingKind::Uniform)],
    };
    reflected(ROOT).check_contract(&depth).unwrap();
}
