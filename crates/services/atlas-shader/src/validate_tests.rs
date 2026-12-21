use crate::errors;
use crate::{validate, validate_wgsl, Library, Options};

const COMMON: &str = "// common helpers\nfn half(x: f32) -> f32 {\n    return x * 0.5;\n}\n";

const ENTRY: &str = "@fragment\nfn fs() -> @location(0) vec4<f32> {\n    return vec4<f32>(half(1.0), 0.0, 0.0, 1.0);\n}\n";

fn library(root: &str) -> Library {
    let mut library = Library::new();
    library.add("t::common", "src/common.wgsl", COMMON);
    library.add("t::root", "src/root.wgsl", root);
    library
}

#[test]
fn a_valid_composed_shader_validates() {
    let root = format!("import t::common;\n{ENTRY}");
    let composed = library(&root).compose("t::root", &Options::new()).unwrap();
    validate(&composed).unwrap();
}

#[test]
fn an_error_points_at_the_original_file_and_line() {
    // Line 4 of the root module calls a function that does not exist; in the composed text it
    // is line 7, after the four lines of the common module (the import line is gone).
    let root = "import t::common;\n@fragment\nfn fs() -> @location(0) vec4<f32> {\n    return vec4<f32>(missing(1.0), 0.0, 0.0, 1.0);\n}\n";
    let composed = library(root).compose("t::root", &Options::new()).unwrap();
    let error = validate(&composed).unwrap_err();
    assert_eq!(error.code(), errors::INVALID.code);
    let d = error.to_diagnostic();
    let at = d.location.clone().unwrap();
    assert_eq!(
        (at.file.as_str(), at.line),
        ("src/root.wgsl", 4),
        "{}",
        d.message
    );
    assert!(at.column > 1, "{at:?}");
    assert!(d.message.contains("src/root.wgsl:4:"), "{}", d.message);
    assert!(d.message.contains("missing"), "{}", d.message);
}

#[test]
fn naga_error_span_maps_to_the_module_line() {
    // A type error the validator (not the parser) finds, in the imported module.
    let mut library = Library::new();
    library.add(
        "v::common",
        "lib/common.wgsl",
        "// one\n// two\nfn bad() -> f32 {\n    return 1u;\n}\n",
    );
    library.add(
        "v::root",
        "lib/root.wgsl",
        "import v::common;\n@fragment\nfn fs() -> @location(0) vec4<f32> {\n    return vec4<f32>(bad());\n}\n",
    );
    let composed = library.compose("v::root", &Options::new()).unwrap();
    let error = validate(&composed).unwrap_err();
    assert_eq!(error.code(), errors::INVALID.code);
    let at = error.to_diagnostic().location.unwrap();
    assert_eq!(at.file, "lib/common.wgsl");
    assert!((3..=4).contains(&at.line), "{at:?}");
}

#[test]
fn if_branches_are_removed_before_validation() {
    // The `@if(debug)` function calls a function that does not exist: off, it is removed and the
    // shader validates; on, the same text fails at its own line.
    let root = "import t::common;\n@if(debug)\nfn broken() -> f32 {\n    return nowhere();\n}\n@fragment\nfn fs() -> @location(0) vec4<f32> {\n    @if(debug) let unused = broken();\n    return vec4<f32>(half(1.0));\n}\n";
    let lib = library(root);
    let off = lib.compose("t::root", &Options::new()).unwrap();
    assert!(!off.text().contains("nowhere"));
    validate(&off).unwrap();
    let on = lib
        .compose("t::root", &Options::new().with("debug"))
        .unwrap();
    let error = validate(&on).unwrap_err();
    assert_eq!(error.code(), errors::INVALID.code);
    let at = error.to_diagnostic().location.unwrap();
    assert_eq!((at.file.as_str(), at.line), ("src/root.wgsl", 4));
}

#[test]
fn a_parse_error_is_atl_shader_0002_at_its_line() {
    let error = validate_wgsl("one.wgsl", "const A: f32 = 1.0;\nconst B f32 = 2.0;\n").unwrap_err();
    assert_eq!(error.code(), errors::INVALID.code);
    let at = error.to_diagnostic().location.unwrap();
    assert_eq!((at.file.as_str(), at.line), ("one.wgsl", 2));
    validate_wgsl("one.wgsl", "const A: f32 = 1.0;\n").unwrap();
}

/// A file saved half written is the one named, not the next module, where the parser stops.
#[test]
fn a_module_cut_short_is_named_at_its_end() {
    for (cut, line, column) in [
        ("fn one(", 1, 7),
        ("fn one() -> f32 {\n    return 1.0;\n\n", 2, 15),
        ("const ONE: f32 = 1.0 // no end\n", 1, 30),
    ] {
        let mut library = Library::new();
        library.add("m::cut", "cut.wgsl", cut);
        library.add("m::root", "root.wgsl", "import m::cut;\nfn root() {}\n");
        let composed = library.compose("m::root", &Options::new()).unwrap();
        let error = crate::validate(&composed).unwrap_err().to_diagnostic();
        let at = error.location.unwrap();
        let found = (at.file.as_str(), at.line, at.column);
        assert_eq!(found, ("cut.wgsl", line, column), "{cut}");
    }
    // A whole module before a wrong one is not blamed.
    let mut library = Library::new();
    library.add("m::good", "good.wgsl", "fn good() {}\n// the end");
    library.add("m::root", "root.wgsl", "import m::good;\nwrong root;\n");
    let composed = library.compose("m::root", &Options::new()).unwrap();
    let error = crate::validate(&composed).unwrap_err().to_diagnostic();
    let at = error.location.unwrap();
    assert_eq!((at.file.as_str(), at.line), ("root.wgsl", 2));
}
