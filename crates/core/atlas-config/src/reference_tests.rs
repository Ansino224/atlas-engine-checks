//! Tests of `reference`: the generated settings reference.

use crate::{Apply, Authority, Config, Scope, Spec, Status, Visibility};

fn config() -> Config {
    Config::new(vec![
        Spec::new("gfx.shadows", 2_i64)
            .range(0.0, 4.0)
            .scope(Scope::Presentation)
            .apply(Apply::NextFrame)
            .doc("Shadow quality"),
        Spec::new("gfx.mode", "windowed")
            .choices(&["windowed", "fullscreen"])
            .scope(Scope::Presentation),
        Spec::new("net.tick", 60_i64)
            .unit("Hz")
            .scope(Scope::Security)
            .authority(Authority::ServerOwned)
            .visibility(Visibility::ServerOnly)
            .doc("Server tick rate"),
        Spec::new("debug.god", false).cheat(),
        Spec::new("engine.build", "dev")
            .read_only()
            .doc("Build kind"),
        Spec::new("gfx.old", 1_i64).status(Status::Deprecated {
            replaced_by: Some("gfx.shadows"),
            note: "use shadows",
        }),
        Spec::new("x.new", 1_i64).status(Status::Experimental),
    ])
    .unwrap()
}

#[test]
fn the_reference_groups_keys_by_their_first_part_in_order() {
    let text = config().reference_markdown();
    let groups: Vec<&str> = text.lines().filter_map(|l| l.strip_prefix("## ")).collect();
    assert_eq!(groups, ["debug", "engine", "gfx", "net", "x"]);
    let gfx = text
        .split("## gfx")
        .nth(1)
        .unwrap()
        .split("## net")
        .next()
        .unwrap();
    assert!(gfx.find("`gfx.mode`").unwrap() < gfx.find("`gfx.old`").unwrap());
    assert!(gfx.find("`gfx.old`").unwrap() < gfx.find("`gfx.shadows`").unwrap());
}

#[test]
fn a_row_shows_type_default_range_unit_scope_apply_and_doc() {
    let text = config().reference_markdown();
    let row = |key: &str| {
        text.lines()
            .find(|l| l.starts_with(&format!("| `{key}` |")))
            .unwrap_or_else(|| panic!("no row for {key}"))
            .to_owned()
    };
    let shadows = row("gfx.shadows");
    for part in [
        "integer",
        "`2`",
        "0 to 4",
        "presentation",
        "next frame",
        "Shadow quality",
    ] {
        assert!(shadows.contains(part), "{part} missing in {shadows}");
    }
    assert!(row("gfx.mode").contains("windowed, fullscreen"));
    assert!(row("net.tick").contains("Hz"));
}

#[test]
fn flags_appear_only_when_they_differ_from_the_default() {
    let text = config().reference_markdown();
    let row = |key: &str| {
        text.lines()
            .find(|l| l.starts_with(&format!("| `{key}` |")))
            .unwrap()
            .to_owned()
    };
    let net = row("net.tick");
    assert!(
        net.contains("server-owned") && net.contains("server only"),
        "{net}"
    );
    assert!(row("debug.god").contains("cheat"));
    assert!(row("engine.build").contains("read-only"));
    assert!(row("gfx.old").contains("deprecated, use `gfx.shadows`: use shadows"));
    assert!(row("x.new").contains("experimental"));
    let plain = row("gfx.shadows");
    for word in ["cheat", "read-only", "server", "deprecated", "experimental"] {
        assert!(!plain.contains(word), "{word} in a plain row: {plain}");
    }
    assert!(
        net.contains("not for end users"),
        "scope security is not user editable: {net}"
    );
    assert!(!plain.contains("not for end users"));
}

#[test]
fn the_text_is_the_same_every_time() {
    assert_eq!(config().reference_markdown(), config().reference_markdown());
}

#[test]
fn text_in_cells_cannot_break_the_table() {
    let c = Config::new(vec![Spec::new("a.b", "x | y").doc("one | two\nthree")]).unwrap();
    let text = c.reference_markdown();
    let row = text.lines().find(|l| l.starts_with("| `a.b`")).unwrap();
    // Nine columns make eleven pieces between the unescaped bars, the first and last empty.
    assert_eq!(row.replace("\\|", "").split('|').count(), 11, "{row}");
    assert!(row.contains("one \\| two three"), "{row}");
}
