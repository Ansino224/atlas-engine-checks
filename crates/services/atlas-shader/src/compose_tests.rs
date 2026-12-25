use proptest::prelude::*;

use crate::errors;
use crate::{Library, Options, Origin};

fn library(modules: &[(&str, &str)]) -> Library {
    let mut library = Library::new();
    for (name, text) in modules {
        library.add(name, &format!("{}.wgsl", name.replace("::", "/")), text);
    }
    library
}

#[test]
fn import_is_included_once_in_dependency_order() {
    let lib = library(&[
        ("a::common", "const C: f32 = 1.0;\n"),
        ("a::mid", "import a::common;\nconst M: f32 = C;\n"),
        (
            "a::root",
            "import a::mid;\nimport a::common;\nconst R: f32 = M + C;\n",
        ),
    ]);
    let composed = lib.compose("a::root", &Options::new()).unwrap();
    assert_eq!(
        composed.text(),
        "const C: f32 = 1.0;\nconst M: f32 = C;\nconst R: f32 = M + C;\n"
    );
    let map = composed.source_map();
    assert_eq!(map.len(), 3);
    assert_eq!(
        map.origin(1),
        Some(Origin {
            file: "a/common.wgsl".into(),
            line: 1
        })
    );
    assert_eq!(
        map.origin(2),
        Some(Origin {
            file: "a/mid.wgsl".into(),
            line: 2
        })
    );
    assert_eq!(
        map.origin(3),
        Some(Origin {
            file: "a/root.wgsl".into(),
            line: 3
        })
    );
    assert_eq!(map.origin(4), None);
    assert_eq!(map.origin(0), None);
}

#[test]
fn a_module_without_a_final_newline_still_starts_the_next_on_its_own_line() {
    let lib = library(&[
        ("m::a", "const A: f32 = 1.0;"),
        ("m::b", "import m::a;\nconst B: f32 = A;"),
    ]);
    let composed = lib.compose("m::b", &Options::new()).unwrap();
    assert_eq!(composed.text(), "const A: f32 = 1.0;\nconst B: f32 = A;");
    assert_eq!(composed.source_map().len(), 2);
}

#[test]
fn import_cycle_is_atl_shader_0001() {
    let lib = library(&[("c::a", "import c::b;\n"), ("c::b", "\nimport c::a;\n")]);
    let error = lib.compose("c::a", &Options::new()).unwrap_err();
    assert_eq!(error.code(), errors::COMPOSE.code);
    let d = error.to_diagnostic();
    assert!(d.message.contains("cycle"), "{}", d.message);
    let at = d.location.unwrap();
    assert_eq!((at.file.as_str(), at.line), ("c/b.wgsl", 2));
}

#[test]
fn unknown_import_is_atl_shader_0001() {
    let lib = library(&[("u::a", "// one\nimport u::missing;\n")]);
    let error = lib.compose("u::a", &Options::new()).unwrap_err();
    assert_eq!(error.code(), errors::COMPOSE.code);
    let d = error.to_diagnostic();
    assert!(d.message.contains("u::missing"), "{}", d.message);
    let at = d.location.unwrap();
    assert_eq!((at.file.as_str(), at.line), ("u/a.wgsl", 2));
    let root = library(&[])
        .compose("u::none", &Options::new())
        .unwrap_err();
    assert_eq!(root.code(), errors::COMPOSE.code);
}

#[test]
fn an_import_inside_a_comment_is_not_an_import() {
    let lib = library(&[(
        "k::a",
        "/* import k::gone;\n*/ // import k::gone;\nconst A: f32 = 1.0;\n",
    )]);
    let composed = lib.compose("k::a", &Options::new()).unwrap();
    assert_eq!(
        composed.text(),
        "/* import k::gone;\n*/ // import k::gone;\nconst A: f32 = 1.0;\n"
    );
}

#[test]
fn option_if_removes_the_declaration_when_off() {
    let text = "const A: f32 = 1.0;\n@if(fancy)\nfn extra() -> f32 {\n    return A;\n}\nconst B: f32 = 2.0;\n";
    let lib = library(&[("o::m", text)]);
    let off = lib.compose("o::m", &Options::new()).unwrap();
    assert_eq!(off.text(), "const A: f32 = 1.0;\nconst B: f32 = 2.0;\n");
    assert_eq!(off.source_map().origin(2).unwrap().line, 6);
    let on = lib.compose("o::m", &Options::new().with("fancy")).unwrap();
    assert_eq!(
        on.text(),
        "const A: f32 = 1.0;\nfn extra() -> f32 {\n    return A;\n}\nconst B: f32 = 2.0;\n"
    );
    assert_eq!(on.source_map().origin(2).unwrap().line, 3);
}

#[test]
fn option_if_on_statements_and_expressions() {
    let text = "fn f() -> f32 {\n    var x = 1.0;\n    @if(a && !b) x = 2.0;\n    @if(a || b) { x = x + 1.0; }\n    @if((b)) if x > 0.0 { x = 0.0; } else { x = 5.0; }\n    return x;\n}\n";
    let lib = library(&[("s::m", text)]);
    let none = lib.compose("s::m", &Options::new()).unwrap();
    assert_eq!(
        none.text(),
        "fn f() -> f32 {\n    var x = 1.0;\n    return x;\n}\n"
    );
    let a = lib.compose("s::m", &Options::new().with("a")).unwrap();
    assert_eq!(
        a.text(),
        "fn f() -> f32 {\n    var x = 1.0;\n                 x = 2.0;\n                { x = x + 1.0; }\n    return x;\n}\n"
    );
    let b = lib.compose("s::m", &Options::new().with("b")).unwrap();
    assert_eq!(
        b.text(),
        "fn f() -> f32 {\n    var x = 1.0;\n                { x = x + 1.0; }\n             if x > 0.0 { x = 0.0; } else { x = 5.0; }\n    return x;\n}\n"
    );
}

#[test]
fn option_if_takes_a_whole_for_loop_and_keeps_blank_lines() {
    let text = "fn f() {\n\n    @if(x) for (var i = 0; i < 2; i++) {\n        g();\n    }\n\n    h();\n}\n";
    let lib = library(&[("l::m", text)]);
    let off = lib.compose("l::m", &Options::new()).unwrap();
    assert_eq!(off.text(), "fn f() {\n\n\n    h();\n}\n");
    assert_eq!(off.source_map().origin(4).unwrap().line, 7);
}

#[test]
fn option_if_keeps_the_rest_of_a_line() {
    let lib = library(&[("r::m", "@if(x) const A: f32 = 1.0; const B: f32 = 2.0;\n")]);
    let off = lib.compose("r::m", &Options::new()).unwrap();
    assert_eq!(off.text(), format!("{:27}const B: f32 = 2.0;\n", ""));
    let on = lib.compose("r::m", &Options::new().with("x")).unwrap();
    assert_eq!(
        on.text(),
        "       const A: f32 = 1.0; const B: f32 = 2.0;\n"
    );
}

#[test]
fn a_removed_item_over_two_lines_keeps_the_line_break_before_it() {
    let text = "const A: f32 = 1.0; @if(x) const B: f32 =\n    2.0;\n";
    let lib = library(&[("n::m", text)]);
    let off = lib.compose("n::m", &Options::new()).unwrap();
    assert_eq!(off.text(), "const A: f32 = 1.0;\n");
}

/// L-shader-03: the column of an error is the one in the file, after a removed `@if` too.
#[test]
fn an_error_after_a_removed_if_has_the_column_of_the_file() {
    let text = "@if(x) const A: f32 = 1.0; const B: f32 = nothing;\n";
    let lib = library(&[("r::m", text)]);
    for options in [Options::new(), Options::new().with("x")] {
        let composed = lib.compose("r::m", &options).unwrap();
        let error = crate::validate(&composed).unwrap_err().to_diagnostic();
        let at = error.location.unwrap();
        let column = text.find("nothing").unwrap() + 1;
        assert_eq!((at.line, at.column as usize), (1, column));
    }
}

#[test]
fn a_malformed_if_is_atl_shader_0001() {
    for bad in [
        "@if x const A: f32 = 1.0;\n",
        "@if(a &&) const A: f32 = 1.0;\n",
        "@if(a b) const A: f32 = 1.0;\n",
        "@if((a) const A: f32 = 1.0;\n",
        "@if() const A: f32 = 1.0;\n",
        "@if(a) fn f() {\n",
    ] {
        let lib = library(&[("e::m", bad)]);
        let error = lib.compose("e::m", &Options::new()).unwrap_err();
        assert_eq!(error.code(), errors::COMPOSE.code, "{bad}");
        assert_eq!(error.to_diagnostic().location.unwrap().line, 1, "{bad}");
    }
}

#[test]
fn compose_is_deterministic_across_runs_and_threads() {
    let lib = library(&[
        (
            "d::common",
            "const C: f32 = 1.0;\n@if(x) const X: f32 = 1.0;\n",
        ),
        ("d::a", "import d::common;\nconst A: f32 = C;\n"),
        (
            "d::root",
            "import d::a;\nimport d::common;\n@if(!x) const R: f32 = A;\n",
        ),
    ]);
    let options = Options::new().with("x");
    let first = lib.compose("d::root", &options).unwrap();
    for _ in 0..4 {
        assert_eq!(lib.compose("d::root", &options).unwrap(), first);
    }
    let results: Vec<_> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..4)
            .map(|_| scope.spawn(|| lib.compose("d::root", &options).unwrap()))
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    for composed in results {
        assert_eq!(composed, first);
    }
}

proptest! {
    /// Fuzz-lite: any text (with the composer's own syntax mixed in) composes or fails with a
    /// coded error, never a panic, and the map has one entry per composed line.
    #[test]
    fn any_text_composes_or_fails_with_a_code(parts in proptest::collection::vec(
        prop_oneof![
            Just("@if(".to_owned()), Just(")".to_owned()), Just("{".to_owned()), Just("}".to_owned()),
            Just(";".to_owned()), Just("\n".to_owned()), Just("import p::q;\n".to_owned()),
            Just("/*".to_owned()), Just("*/".to_owned()), Just("//".to_owned()), Just("!".to_owned()),
            Just("&&".to_owned()), Just("else".to_owned()), "[a-z ]{0,6}", "\\PC{0,3}",
        ],
        0..40,
    )) {
        let text: String = parts.concat();
        let lib = library(&[("p::m", &text), ("p::q", "const Q: f32 = 1.0;\n")]);
        for options in [Options::new(), Options::new().with("a")] {
            match lib.compose("p::m", &options) {
                Ok(composed) => {
                    let lines = composed.text().split_inclusive('\n').count();
                    prop_assert_eq!(composed.source_map().len(), lines);
                }
                Err(e) => prop_assert_eq!(e.code(), errors::COMPOSE.code),
            }
        }
    }
}

#[test]
fn an_option_chosen_later_becomes_a_branch() {
    let text = "@if(a) const A: f32 = 1.0;\nfn f() -> f32 {\n    var x = 1.0;\n    @if(a && b) { x = 2.0; }\n    @if(a && c) {\n        x = 3.0;\n    }\n    @if(!a || c) {\n        x = 4.0;\n    }\n    return x;\n}\n";
    let lib = library(&[("w::m", text)]);
    let options = Options::new().with("b").later("a", "later()");
    let composed = lib.compose("w::m", &options).unwrap();
    // What is known decides; the rest is asked when the shader runs. The declaration stays.
    assert_eq!(
        composed.text(),
        "       const A: f32 = 1.0;\nfn f() -> f32 {\n    var x = 1.0;\n    if (later()) { x = 2.0; }\n    if (!(later())) {\n        x = 4.0;\n    }\n    return x;\n}\n"
    );
    assert_eq!(composed.source_map().origin(5).unwrap().line, 8);
    let named: Vec<&str> = composed.named_options().iter().map(|n| &**n).collect();
    assert_eq!(named, ["a", "b", "c"]);
    // With the option known, the other form is as before.
    let on = lib.compose("w::m", &Options::new().with("a")).unwrap();
    assert!(!on.text().contains("x = 2.0") && !on.text().contains("if ("));
}

#[test]
fn an_option_chosen_later_needs_a_block_with_no_else() {
    for item in [
        "@if(a) x = 2.0;",
        "@if(a) if x > 0.0 { x = 2.0; }",
        "@if(a) { x = 2.0; } else { x = 3.0; }",
    ] {
        let text = format!("fn f() {{\n    var x = 1.0;\n    {item}\n}}\n");
        let lib = library(&[("w::m", &text)]);
        let options = Options::new().later("a", "later()");
        let error = lib.compose("w::m", &options).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-SHADER-0001", "{item}");
        assert_eq!(error.to_diagnostic().location.unwrap().line, 3, "{item}");
        assert!(error.to_string().contains("not `static`"), "{error}");
    }
}
