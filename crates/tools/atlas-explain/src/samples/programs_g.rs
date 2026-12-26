//! Sample programs, group g: domain LANG (script syntax). The table is in `samples.rs`.

// Clippy accepts a wildcard of `super` when the crate is built for tests, so the expectation holds only otherwise.
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the programs share the imports and helpers of the table file"
    )
)]
use super::*;

pub(super) fn lang_0001() -> AtlasError {
    let parsed = atlas_script_as::parse("main.as", "int a = $1;");
    parsed.into_result().err().unwrap_or_else(unexpected)
}

pub(super) fn lang_0002() -> AtlasError {
    let parsed = atlas_script_as::parse("main.as", "string s = \"open;\n");
    parsed.into_result().err().unwrap_or_else(unexpected)
}

pub(super) fn lang_0003() -> AtlasError {
    let parsed = atlas_script_as::parse("main.as", "int a; /* never closed");
    parsed.into_result().err().unwrap_or_else(unexpected)
}

pub(super) fn lang_0004() -> AtlasError {
    let parsed = atlas_script_as::parse("main.as", "int a = 0x;");
    parsed.into_result().err().unwrap_or_else(unexpected)
}

pub(super) fn lang_0005() -> AtlasError {
    let parsed = atlas_script_as::parse("main.as", "void main() { int x = 1 }");
    parsed.into_result().err().unwrap_or_else(unexpected)
}

pub(super) fn lang_0006() -> AtlasError {
    let parsed = atlas_script_as::parse("main.as", "void main() { else x = 1; }");
    parsed.into_result().err().unwrap_or_else(unexpected)
}

pub(super) fn lang_0007() -> AtlasError {
    let parsed = atlas_script_as::parse("main.as", "void main() {\n    int x = 1;\n");
    parsed.into_result().err().unwrap_or_else(unexpected)
}

pub(super) fn lang_0008() -> AtlasError {
    let deep = format!("int a = {}1{};", "(".repeat(200), ")".repeat(200));
    let parsed = atlas_script_as::parse("main.as", &deep);
    parsed.into_result().err().unwrap_or_else(unexpected)
}

pub(super) fn lang_0009() -> AtlasError {
    atlas_script_as::format("main.as", "int = ;")
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn lang_0010() -> AtlasError {
    let compiled = atlas_script_as::compile("main.as", "int f() { return missing; }");
    compiled.into_module().err().unwrap_or_else(unexpected)
}

pub(super) fn lang_0011() -> AtlasError {
    let compiled = atlas_script_as::compile("main.as", "int x = 1.5;");
    compiled.into_module().err().unwrap_or_else(unexpected)
}

pub(super) fn lang_0012() -> AtlasError {
    let compiled = atlas_script_as::compile("main.as", "class Point { int x; }");
    compiled.into_module().err().unwrap_or_else(unexpected)
}

pub(super) fn lang_0013() -> AtlasError {
    let compiled = atlas_script_as::compile("main.as", "void f() {}\nvoid f() {}");
    compiled.into_module().err().unwrap_or_else(unexpected)
}

pub(super) fn lang_0014() -> AtlasError {
    let text = "int add(int a, int b) { return a + b; }\nint three = add(1);";
    let compiled = atlas_script_as::compile("main.as", text);
    compiled.into_module().err().unwrap_or_else(unexpected)
}

pub(super) fn lang_0015() -> AtlasError {
    let text = "const int limit = 10;\nvoid f() { limit = 11; }";
    let compiled = atlas_script_as::compile("main.as", text);
    compiled.into_module().err().unwrap_or_else(unexpected)
}

pub(super) fn lang_0016() -> AtlasError {
    let compiled = atlas_script_as::compile("main.as", "bool f() { return true + 1; }");
    compiled.into_module().err().unwrap_or_else(unexpected)
}

pub(super) fn lang_0017() -> AtlasError {
    let compiled = atlas_script_as::compile("main.as", "void f() { break; }");
    compiled.into_module().err().unwrap_or_else(unexpected)
}

pub(super) fn lang_0018() -> AtlasError {
    let text = "int sign(int n) { if (n > 0) return 1; }";
    let compiled = atlas_script_as::compile("main.as", text);
    compiled.into_module().err().unwrap_or_else(unexpected)
}

pub(super) fn lang_0019() -> AtlasError {
    let text = "int f(int n) { switch (n) { case 1: return 1; case 1: return 2; } return 0; }";
    let compiled = atlas_script_as::compile("main.as", text);
    compiled.into_module().err().unwrap_or_else(unexpected)
}

pub(super) fn lang_0020() -> AtlasError {
    let text = "void f() { int count = 0; count(); }";
    let compiled = atlas_script_as::compile("main.as", text);
    compiled.into_module().err().unwrap_or_else(unexpected)
}

pub(super) fn lang_0021() -> AtlasError {
    let compiled = atlas_script_as::compile("main.as", "uint64 big = 99999999999999999999;");
    compiled.into_module().err().unwrap_or_else(unexpected)
}

/// The first diagnostic of a script file compiled without bindings.
fn lang_first(text: &str) -> AtlasError {
    let compiled = atlas_script_as::compile("scripts/Mover.as", text);
    compiled.into_module().err().unwrap_or_else(unexpected)
}

pub(super) fn lang_0022() -> AtlasError {
    lang_first("[export, colour] float speed = 2.0f;\n[behaviour] void tick() {}")
}

pub(super) fn lang_0023() -> AtlasError {
    lang_first("[behaviour] void tick() {\n    [export] int count = 0;\n}")
}

pub(super) fn lang_0024() -> AtlasError {
    lang_first("[export] string label = \"a\";\n[behaviour] void tick() {}")
}

pub(super) fn lang_0025() -> AtlasError {
    lang_first("[export] float speed = 1.0f + 2.0f;\n[behaviour] void tick() {}")
}

pub(super) fn lang_0026() -> AtlasError {
    lang_first("[export, range(20, 0)] float speed = 2.0f;\n[behaviour] void tick() {}")
}

pub(super) fn lang_0027() -> AtlasError {
    lang_first("[export] float speed = 2.0f;\nvoid tick() {}")
}

pub(super) fn lang_0028() -> AtlasError {
    lang_first("[export, range(20)] float speed = 2.0f;\n[behaviour] void tick() {}")
}

pub(super) fn lang_0029() -> AtlasError {
    lang_first("Vec3 up() {\n    return Vec3(0, 1, 0);\n}")
}
