//! Sample programs, group ats: domain ATS (the front end of `AtlasScript`, `atlas-script-ats`). The
//! table is in `samples.rs`.

// Clippy accepts a wildcard of `super` when the crate is built for tests, so the expectation holds only otherwise.
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the programs share the imports and helpers of the table file"
    )
)]
use super::*;

pub(super) fn ats_0001() -> AtlasError {
    let mut parsed = atlas_script_ats::parse("main.ats", "const HALF = 0.5\n");
    AtlasError::coded(parsed.diagnostics.remove(0))
}

pub(super) fn ats_0002() -> AtlasError {
    let text = "#! atlas-script 1.0\n";
    let parsed = atlas_script_ats::parse("main.ats", text);
    parsed.into_result().err().unwrap_or_else(unexpected)
}

pub(super) fn ats_0003() -> AtlasError {
    let text = "#! atlas script 9\n";
    let parsed = atlas_script_ats::parse("main.ats", text);
    parsed.into_result().err().unwrap_or_else(unexpected)
}

pub(super) fn ats_0004() -> AtlasError {
    let text = "#! atlas script 1\nfunc f():\n\tshow(1)\n";
    let parsed = atlas_script_ats::parse("main.ats", text);
    parsed.into_result().err().unwrap_or_else(unexpected)
}

pub(super) fn ats_0005() -> AtlasError {
    let text = "#! atlas script 1\nfunc f():\n  show(1)\n";
    let parsed = atlas_script_ats::parse("main.ats", text);
    parsed.into_result().err().unwrap_or_else(unexpected)
}

pub(super) fn ats_0006() -> AtlasError {
    let text = "#! atlas script 1\nconst PRICE = $5\n";
    let parsed = atlas_script_ats::parse("main.ats", text);
    parsed.into_result().err().unwrap_or_else(unexpected)
}

pub(super) fn ats_0007() -> AtlasError {
    let text = "#! atlas script 1\nconst BOTH = true && false\n";
    let parsed = atlas_script_ats::parse("main.ats", text);
    parsed.into_result().err().unwrap_or_else(unexpected)
}

pub(super) fn ats_0008() -> AtlasError {
    let text = "#! atlas script 1\nconst CAFE\u{301} = 1\n";
    let parsed = atlas_script_ats::parse("main.ats", text);
    parsed.into_result().err().unwrap_or_else(unexpected)
}

pub(super) fn ats_0009() -> AtlasError {
    let text = "#! atlas script 1\nconst HALF = .5\n";
    let parsed = atlas_script_ats::parse("main.ats", text);
    parsed.into_result().err().unwrap_or_else(unexpected)
}

pub(super) fn ats_0010() -> AtlasError {
    let text = "#! atlas script 1\nconst WORD = \"open\n";
    let parsed = atlas_script_ats::parse("main.ats", text);
    parsed.into_result().err().unwrap_or_else(unexpected)
}

pub(super) fn ats_0011() -> AtlasError {
    let text = "#! atlas script 1\nconst PATH = \"saves\\game\"\n";
    let parsed = atlas_script_ats::parse("main.ats", text);
    parsed.into_result().err().unwrap_or_else(unexpected)
}

pub(super) fn ats_0012() -> AtlasError {
    let text = "#! atlas script 1\nconst WORD = \"a { b\"\n";
    let parsed = atlas_script_ats::parse("main.ats", text);
    parsed.into_result().err().unwrap_or_else(unexpected)
}

pub(super) fn ats_0013() -> AtlasError {
    let text = "#! atlas script 1\nconst WORD = \"{HALF:0,2}\"\n";
    let parsed = atlas_script_ats::parse("main.ats", text);
    parsed.into_result().err().unwrap_or_else(unexpected)
}

pub(super) fn ats_0014() -> AtlasError {
    let text = "#! atlas script 1\nfunc f()\n    show(1)\n";
    let parsed = atlas_script_ats::parse("main.ats", text);
    parsed.into_result().err().unwrap_or_else(unexpected)
}

pub(super) fn ats_0015() -> AtlasError {
    let text = "#! atlas script 1\nfunc f():\n    else: show(1)\n";
    let parsed = atlas_script_ats::parse("main.ats", text);
    parsed.into_result().err().unwrap_or_else(unexpected)
}

pub(super) fn ats_0016() -> AtlasError {
    let text = "#! atlas script 1\nconst LIST = [1, 2\n";
    let parsed = atlas_script_ats::parse("main.ats", text);
    parsed.into_result().err().unwrap_or_else(unexpected)
}

pub(super) fn ats_0017() -> AtlasError {
    let deep = format!(
        "#! atlas script 1\nconst A = {}1{}\n",
        "(".repeat(200),
        ")".repeat(200)
    );
    let parsed = atlas_script_ats::parse("main.ats", &deep);
    parsed.into_result().err().unwrap_or_else(unexpected)
}

pub(super) fn ats_0018() -> AtlasError {
    let text = "#! atlas script 1\nfunc f():\n    if score = 10: show(1)\n";
    let parsed = atlas_script_ats::parse("main.ats", text);
    parsed.into_result().err().unwrap_or_else(unexpected)
}

pub(super) fn ats_0019() -> AtlasError {
    let text = "#! atlas script 1\nconst LOW = 0 < A < 10\n";
    let parsed = atlas_script_ats::parse("main.ats", text);
    parsed.into_result().err().unwrap_or_else(unexpected)
}

pub(super) fn ats_0020() -> AtlasError {
    let text = "#! atlas script 1\nfunc f():\n    while open():\n";
    let parsed = atlas_script_ats::parse("main.ats", text);
    parsed.into_result().err().unwrap_or_else(unexpected)
}

pub(super) fn ats_0021() -> AtlasError {
    let text = "#! atlas script 1\nfunc f():\n    return\n    show(1)\n";
    let parsed = atlas_script_ats::parse("main.ats", text);
    parsed.into_result().err().unwrap_or_else(unexpected)
}

pub(super) fn ats_0022() -> AtlasError {
    let text = "#! atlas script 1\nfunc f():\n    ## Shows it.\n    show(1)\n";
    let parsed = atlas_script_ats::parse("main.ats", text);
    parsed.into_result().err().unwrap_or_else(unexpected)
}

pub(super) fn ats_0023() -> AtlasError {
    let text = "#! atlas script 1\nfunc match():\n    pass\n";
    let parsed = atlas_script_ats::parse("main.ats", text);
    parsed.into_result().err().unwrap_or_else(unexpected)
}

pub(super) fn ats_0024() -> AtlasError {
    let text = "#! atlas script 1\nfunc Open():\n    pass\n";
    let parsed = atlas_script_ats::parse("main.ats", text);
    parsed.into_result().err().unwrap_or_else(unexpected)
}

pub(super) fn ats_0025() -> AtlasError {
    let text = "#! atlas script 1\nconst PLACE = make(x: 1, 2)\n";
    let parsed = atlas_script_ats::parse("main.ats", text);
    parsed.into_result().err().unwrap_or_else(unexpected)
}

pub(super) fn ats_0026() -> AtlasError {
    let text = "#! atlas script 1\nfunc f():\n    wait a() and b() or c()\n";
    let parsed = atlas_script_ats::parse("main.ats", text);
    parsed.into_result().err().unwrap_or_else(unexpected)
}

pub(super) fn ats_0027() -> AtlasError {
    let text = "#! atlas script 1\nfunc f():\n    let door = find() else: show(1)\n";
    let parsed = atlas_script_ats::parse("main.ats", text);
    parsed.into_result().err().unwrap_or_else(unexpected)
}

pub(super) fn ats_0028() -> AtlasError {
    let text = "#! atlas script 1\nfunc f():\n    stop\n";
    let parsed = atlas_script_ats::parse("main.ats", text);
    parsed.into_result().err().unwrap_or_else(unexpected)
}

pub(super) fn ats_0029() -> AtlasError {
    let text = "#! atlas script 1\nlet speed = 3\n";
    let parsed = atlas_script_ats::parse("main.ats", text);
    parsed.into_result().err().unwrap_or_else(unexpected)
}

pub(super) fn ats_0030() -> AtlasError {
    let text = "#! atlas script 1\nfunc f():\n    1 + 2\n";
    let parsed = atlas_script_ats::parse("main.ats", text);
    parsed.into_result().err().unwrap_or_else(unexpected)
}

pub(super) fn ats_0031() -> AtlasError {
    let text = "int a = 1;\nint b = 2;\n";
    let parsed = atlas_script_ats::parse("main.ats", text);
    parsed.into_result().err().unwrap_or_else(unexpected)
}

pub(super) fn ats_0032() -> AtlasError {
    atlas_script_ats::format("main.ats", "#! atlas script 1\nconst A = \n")
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn ats_0033() -> AtlasError {
    let parsed = atlas_script_ats::parse("main.ats", "#! atlas script 1\nfunc f():\n    pass\n");
    AtlasError::coded(atlas_script_ats::unbuilt(&parsed.tree).remove(0))
}
