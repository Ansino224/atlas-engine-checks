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
    let parsed = atlas_script_ats::parse("main.ats", "#! atlas script 1\nenum Way: left, right\n");
    AtlasError::coded(atlas_script_ats::unbuilt(&parsed.tree).remove(0))
}

/// What the checker says first about `text`, in a project with two components.
fn refused(text: &str) -> AtlasError {
    let mut types = TypeRegistry::new();
    let known = types
        .register_component::<atlas_scene::LocalTransform>()
        .and_then(|()| types.register_component::<atlas_scene::AudioSource>())
        .and_then(|()| atlas_script::register_math(&mut types));
    if let Err(error) = known {
        return error;
    }
    let bindings = atlas_script::Bindings::from_registry(&types);
    let checked = atlas_script_ats::check("main.ats", text, &bindings);
    checked.into_script().err().unwrap_or_else(unexpected)
}

pub(super) fn ats_0034() -> AtlasError {
    refused(
        r"#! atlas script 1
system drive(var place: LocalTransform):
    place.translation.x += spede * dt
",
    )
}

pub(super) fn ats_0035() -> AtlasError {
    refused(
        r"#! atlas script 1
func ready(lives: int) -> bool:
    return lives and true
",
    )
}

pub(super) fn ats_0036() -> AtlasError {
    refused(
        r"#! atlas script 1
func heal(hp: int) -> int:
    let hp = 100
    return hp
",
    )
}

pub(super) fn ats_0037() -> AtlasError {
    refused(
        r"#! atlas script 1
func half(x: float) -> int:
    return x / 2
",
    )
}

pub(super) fn ats_0038() -> AtlasError {
    refused(
        r"#! atlas script 1
func full() -> int:
    var hp: int = 2.5
    return hp
",
    )
}

pub(super) fn ats_0039() -> AtlasError {
    refused(
        r"#! atlas script 1
func hurt() -> int:
    let hp = 100
    hp -= 5
    return hp
",
    )
}

pub(super) fn ats_0040() -> AtlasError {
    refused(
        r"#! atlas script 1
system lift(place: LocalTransform):
    place.translation.y = 1.0
",
    )
}

pub(super) fn ats_0041() -> AtlasError {
    refused(
        r"#! atlas script 1
system lift(var place: LocalTransform):
    place.translatoin.y = 1.0
",
    )
}

pub(super) fn ats_0042() -> AtlasError {
    refused(
        r"#! atlas script 1
func half(x: float) -> float:
    return x / 2

func f() -> float:
    return half(1.0, 2.0)
",
    )
}

pub(super) fn ats_0043() -> AtlasError {
    refused(
        r#"#! atlas script 1
func greet(name: text) -> text:
    return "hi " + name
"#,
    )
}

pub(super) fn ats_0044() -> AtlasError {
    refused(
        r"#! atlas script 1
func half(x: f32) -> float:
    return x * 0.5
",
    )
}

pub(super) fn ats_0045() -> AtlasError {
    refused(
        r"#! atlas script 1
func sign(x: float) -> int:
    if x > 0.0:
        return 1
",
    )
}

pub(super) fn ats_0046() -> AtlasError {
    refused(
        r"#! atlas script 1
system lift(place: LocalTransfrom):
    pass
",
    )
}

pub(super) fn ats_0047() -> AtlasError {
    refused(
        r"#! atlas script 1
const START = random.real()
",
    )
}

pub(super) fn ats_0048() -> AtlasError {
    refused(
        r"#! atlas script 1
const EACH = 10 // (5 - 5)
",
    )
}

pub(super) fn ats_0049() -> AtlasError {
    refused(
        r"#! atlas script 1
func step(speed: float) -> float:
    return speed * dt
",
    )
}

pub(super) fn ats_0050() -> AtlasError {
    refused(
        r#"#! atlas script 1
func warn():
    log("low")

func f():
    let said = warn()
"#,
    )
}

pub(super) fn ats_0051() -> AtlasError {
    refused(
        r"#! atlas script 1
const COUNT = 9_223_372_036_854_775_808
",
    )
}

pub(super) fn ats_0052() -> AtlasError {
    refused(
        r"#! atlas script 1
func clamp(x: float) -> float:
    return x
",
    )
}

pub(super) fn ats_0053() -> AtlasError {
    refused(
        r"#! atlas script 1
func f(x: flot):
    pass
",
    )
}

pub(super) fn ats_0054() -> AtlasError {
    refused(
        r"#! atlas script 1
func f(x: float):
    return x
",
    )
}

pub(super) fn ats_0055() -> AtlasError {
    refused(
        r"#! atlas script 1
system lift(var place: LocalTransform, other: LocalTransform):
    pass
",
    )
}

pub(super) fn ats_0056() -> AtlasError {
    refused(
        r"#! atlas script 1
const SPEED = 3.0

func f() -> float:
    return SPEED(2.0)
",
    )
}

pub(super) fn ats_0057() -> AtlasError {
    refused(
        r#"#! atlas script 1
system hear(source: AudioSource):
    log("{source.sound}")
"#,
    )
}

pub(super) fn ats_0058() -> AtlasError {
    refused(
        r"#! atlas script 1
component Lamp:
    @rnage(0, 20)
    export var speed = 6.0
",
    )
}

pub(super) fn ats_0059() -> AtlasError {
    refused(
        r"#! atlas script 1
component Lamp:
    @range(0, 20)
    var speed = 6.0
",
    )
}

pub(super) fn ats_0060() -> AtlasError {
    refused(
        r"#! atlas script 1
component Lamp:
    @range(20, 0)
    export var speed = 6.0
",
    )
}

pub(super) fn ats_0061() -> AtlasError {
    refused(
        r"#! atlas script 1
component Lamp:
    var steps: int
",
    )
}

pub(super) fn ats_0062() -> AtlasError {
    refused(
        r"#! atlas script 1
component Lamp:
    var left = maximum
    var maximum = 100.0
",
    )
}

pub(super) fn ats_0063() -> AtlasError {
    refused(
        r#"#! atlas script 1
component Lamp:
    on start:
        log("on")

    on start:
        log("ready")
"#,
    )
}

pub(super) fn ats_0064() -> AtlasError {
    refused(
        r"#! atlas script 1
func height() -> float:
    return entity.position.y
",
    )
}
