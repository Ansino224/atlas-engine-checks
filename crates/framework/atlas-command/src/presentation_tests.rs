//! Presentation data of a command (finding D5): optional, stored and returned, never evaluated.

use atlas_reflect::Value;

use crate::test_support::{dispatcher, empty};
use crate::{
    CommandSpec, Detail, Dispatcher, Done, Grants, HostKind, Presentation, Registry, Schema, Tier,
};

fn spec(id: &str) -> CommandSpec {
    CommandSpec::new(
        id,
        "Save the file",
        Tier::Edit,
        Schema::Object(vec![]),
        Schema::Bool,
        empty(),
    )
}

fn register(spec: CommandSpec) -> atlas_core::Result<Dispatcher<()>> {
    let mut r = Registry::<()>::new();
    r.register(spec, |(), _| Ok(Done::new(Value::Bool(true))))?;
    Ok(Dispatcher::new(r, HostKind::Headless))
}

#[test]
fn a_registration_without_presentation_has_none() {
    let d = dispatcher(Grants::read_only());
    let spec = d.spec("doc.add").unwrap();
    assert_eq!(spec.presentation, Presentation::default());
    assert!(spec.presentation.is_empty());
    let hit = &d.find("doc.add", Detail::Names, 1)[0];
    assert_eq!(hit.presentation, Presentation::default());
}

#[test]
fn presentation_is_stored_and_returned_by_spec_and_find() {
    let full = spec("file.save")
        .title("cmd.file.save")
        .icon("save")
        .shortcut("Ctrl+S")
        .when("editor.focus && !playing")
        .category("file");
    let d = register(full).unwrap();
    let want = Presentation {
        title_key: Some("cmd.file.save".into()),
        icon: Some("save".into()),
        default_shortcut: Some("Ctrl+S".into()),
        when: Some("editor.focus && !playing".into()),
        category: Some("file".into()),
    };
    assert_eq!(d.spec("file.save").unwrap().presentation, want);
    assert!(!want.is_empty());
    for detail in [Detail::Names, Detail::Summary, Detail::Schema] {
        assert_eq!(d.find("file.save", detail, 1)[0].presentation, want);
    }
    // One field alone is enough to be "not empty".
    for one in [
        spec("a.b").title("t"),
        spec("a.b").icon("i"),
        spec("a.b").shortcut("F2"),
        spec("a.b").when("x"),
        spec("a.b").category("c"),
    ] {
        assert!(!one.presentation.is_empty());
    }
}

#[test]
fn the_when_text_is_not_evaluated_or_parsed() {
    let d = register(spec("file.save").when("((( not an expression")).unwrap();
    assert_eq!(
        d.spec("file.save").unwrap().presentation.when.as_deref(),
        Some("((( not an expression")
    );
    let mut state = ();
    let me = crate::Actor::person("ana").unwrap();
    let mut d = d;
    d.set_default_grants(Grants::read_only().with(Tier::Edit));
    d.run(&mut state, &me, &crate::Request::new("file.save", empty()))
        .expect("presentation never changes dispatch");
}

#[test]
fn empty_overlong_or_control_text_is_refused() {
    let long = "k".repeat(129);
    let fits = "k".repeat(128);
    register(spec("a.b").title(&fits)).unwrap();
    let bad: Vec<CommandSpec> = vec![
        spec("a.b").title(""),
        spec("a.b").title(&long),
        spec("a.b").icon("two\nlines"),
        spec("a.b").shortcut(""),
        spec("a.b").when(&long),
        spec("a.b").category("tab\there"),
        spec("a.b").icon(""),
        spec("a.b").when(""),
        spec("a.b").category(""),
    ];
    for (n, one) in bad.into_iter().enumerate() {
        let refused = register(one)
            .err()
            .unwrap_or_else(|| panic!("case {n} accepted"));
        assert_eq!(refused.code().to_string(), "ATL-CMD-0003", "case {n}");
        assert!(refused.to_string().contains("presentation"), "{refused}");
    }
}

#[test]
fn the_dispatcher_lists_every_declaration_by_id() {
    let d = dispatcher(Grants::read_only());
    let ids: Vec<&str> = d.specs().map(|s| s.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "build.run",
            "doc.add",
            "doc.count",
            "doc.liar",
            "doc.wipe",
            "view.focus"
        ]
    );
}
