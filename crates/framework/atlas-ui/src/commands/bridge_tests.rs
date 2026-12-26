//! The command bridge: ids resolve against a catalog, availability drives the DISABLED flag, the
//! registry adapter runs real commands.

use atlas_command::{
    Actor, CommandSpec, Dispatcher, Done, Grants, HostKind, Registry, Schema, Tier,
};
use atlas_core::Result;
use atlas_reflect::Value;
use atlas_ui_style::component::StateFlags;

use super::bridge::{CommandBridge, CommandResult};
use super::catalog::{
    Availability, CommandCatalog, CommandInfo, CommandSink, CommandTable, RegistryCatalog,
    RegistrySink,
};
use super::when::{Context, When};
use crate::errors::COMMAND_UNKNOWN;
use crate::input::test_support::{boxed, button, key, lay, ptr, put, scene};
use crate::input::{Action, EventKind, PointerKind};
use crate::{Decl, InputRouter, NodeKind};

#[derive(Default)]
struct Log(Vec<(String, Value)>);

impl CommandSink for Log {
    fn run(&mut self, id: &str, args: &Value) -> Result<()> {
        self.0.push((id.to_owned(), args.clone()));
        Ok(())
    }
}

fn table() -> CommandTable {
    let mut t = CommandTable::new();
    let mut save = CommandInfo::new("file.save", "cmd.file.save");
    save.icon = Some("save".into());
    save.shortcut = Some("Ctrl+S".into());
    save.when = Some(When::parse("!play").unwrap());
    save.disabled_tooltip_key = Some("cmd.disabled.playing".into());
    t.add(save);
    t.add(CommandInfo::new("edit.undo", "cmd.edit.undo"));
    t
}

fn ctx(play: bool) -> Context {
    let mut c = Context::new();
    c.set_bool("play", play);
    c
}

#[test]
fn the_table_gives_titles_icons_shortcuts_and_availability() {
    let t = table();
    let info = t.info("file.save").unwrap();
    assert_eq!(info.title_key, "cmd.file.save");
    assert_eq!(info.icon.as_deref(), Some("save"));
    assert_eq!(info.shortcut.as_deref(), Some("Ctrl+S"));
    assert_eq!(
        t.availability("file.save", &ctx(false)),
        Availability::Enabled
    );
    assert_eq!(
        t.availability("file.save", &ctx(true)),
        Availability::Disabled
    );
    assert_eq!(
        t.availability("nope.nope", &ctx(false)),
        Availability::Unknown
    );
}

fn surface() -> (crate::UiTree, InputRouter, CommandBridge) {
    let decl = boxed("root")
        .child(button("save"))
        .child(button("undo"))
        .child(button("ghost"));
    let mut tree = scene(&decl);
    put(&mut tree, "root/save", [0.0, 0.0, 100.0, 40.0]);
    put(&mut tree, "root/undo", [0.0, 50.0, 100.0, 40.0]);
    put(&mut tree, "root/ghost", [0.0, 100.0, 100.0, 40.0]);
    lay(&mut tree);
    let mut router = InputRouter::new();
    let mut bridge = CommandBridge::new();
    bridge.bind(
        &mut router,
        key(&tree, "root/save"),
        "file.save",
        Value::Struct(vec![]),
    );
    bridge.bind(
        &mut router,
        key(&tree, "root/undo"),
        "edit.undo",
        Value::Struct(vec![("steps".into(), Value::Int(2))]),
    );
    bridge.bind(
        &mut router,
        key(&tree, "root/ghost"),
        "no.such",
        Value::Struct(vec![]),
    );
    (tree, router, bridge)
}

#[test]
fn a_click_runs_the_command_with_its_arguments() {
    let (mut tree, mut router, mut bridge) = surface();
    let mut sink = Log::default();
    let t = table();
    let c = ctx(false);
    bridge.sync(&mut tree, &t, &c);
    let mut out: Vec<Action> = Vec::new();
    for (kind, time) in [(PointerKind::Down, 0), (PointerKind::Up, 10)] {
        router.handle(&mut tree, &ptr(kind, 10.0, 60.0, time), &mut out);
    }
    let results = bridge.apply(&t, &mut sink, &c, &out);
    assert_eq!(results.len(), 1);
    assert!(matches!(results[0].1, CommandResult::Ran));
    assert_eq!(
        sink.0,
        vec![(
            "edit.undo".to_owned(),
            Value::Struct(vec![("steps".into(), Value::Int(2))])
        )]
    );
}

#[test]
fn calls_pair_each_command_with_the_arguments_of_its_source() {
    let (mut tree, mut router, bridge) = surface();
    let mut out: Vec<Action> = Vec::new();
    for (kind, time) in [(PointerKind::Down, 0), (PointerKind::Up, 10)] {
        router.handle(&mut tree, &ptr(kind, 10.0, 60.0, time), &mut out);
    }
    let click = out
        .iter()
        .find(|a| matches!(a, Action::Event(d) if matches!(d.event, EventKind::Click { .. })))
        .cloned()
        .expect("a click on undo");
    // The same command again from a shortcut: no source node, so no arguments.
    out.push(Action::Command("edit.undo".into()));
    // A command other than the clicked node's does not take that node's arguments.
    out.push(click);
    out.push(Action::Command("file.save".into()));
    let steps = Value::Struct(vec![("steps".into(), Value::Int(2))]);
    let none = Value::Struct(vec![]);
    assert_eq!(
        bridge.calls(&out),
        vec![
            ("edit.undo".to_owned(), steps),
            ("edit.undo".to_owned(), none.clone()),
            ("file.save".to_owned(), none),
        ]
    );
}

#[test]
fn a_click_on_the_text_of_a_bound_node_takes_its_arguments() {
    // A menu item's title is a label child that takes the pointer: the click's target is the
    // label, the command is the item's, and so are the arguments.
    let decl = boxed("root").child(button("item").child(Decl::named("title", NodeKind::Label)));
    let mut tree = scene(&decl);
    put(&mut tree, "root/item", [0.0, 0.0, 200.0, 40.0]);
    put(&mut tree, "root/item/title", [0.0, 0.0, 120.0, 40.0]);
    lay(&mut tree);
    let mut router = InputRouter::new();
    let mut bridge = CommandBridge::new();
    let args = Value::Struct(vec![("id".into(), Value::Str("ent_a".into()))]);
    bridge.bind(
        &mut router,
        key(&tree, "root/item"),
        "edit.undo",
        args.clone(),
    );
    let mut out: Vec<Action> = Vec::new();
    for (kind, time) in [(PointerKind::Down, 0), (PointerKind::Up, 10)] {
        router.handle(&mut tree, &ptr(kind, 60.0, 20.0, time), &mut out);
    }
    assert_eq!(bridge.calls(&out), vec![("edit.undo".to_owned(), args)]);
}

#[test]
fn an_unknown_command_is_the_coded_error() {
    let (_tree, _router, bridge) = surface();
    let t = table();
    let mut sink = Log::default();
    let results = bridge.apply(
        &t,
        &mut sink,
        &ctx(false),
        &[Action::Command("no.such".into())],
    );
    match &results[0].1 {
        CommandResult::Failed(e) => assert_eq!(e.code(), COMMAND_UNKNOWN.code),
        _ => panic!("expected a failure"),
    }
    assert!(sink.0.is_empty());
}

#[test]
fn availability_sets_the_disabled_flag_and_the_tooltip_key() {
    let (mut tree, _router, mut bridge) = surface();
    let t = table();
    let save = tree.find(key(&tree, "root/save")).unwrap();
    let undo = tree.find(key(&tree, "root/undo")).unwrap();
    bridge.sync(&mut tree, &t, &ctx(true));
    assert!(tree.flags(save).unwrap().contains(StateFlags::DISABLED));
    assert!(!tree.flags(undo).unwrap().contains(StateFlags::DISABLED));
    assert_eq!(
        bridge.tooltip_key(key(&tree, "root/save")),
        Some("cmd.disabled.playing")
    );
    // A command the catalog does not know is disabled as well.
    let ghost = tree.find(key(&tree, "root/ghost")).unwrap();
    assert!(tree.flags(ghost).unwrap().contains(StateFlags::DISABLED));
    // The context changes: the node is enabled again.
    bridge.sync(&mut tree, &t, &ctx(false));
    assert!(!tree.flags(save).unwrap().contains(StateFlags::DISABLED));
    assert_eq!(bridge.tooltip_key(key(&tree, "root/save")), None);
}

#[test]
fn a_disabled_command_that_still_arrives_does_not_run() {
    let (_tree, _router, bridge) = surface();
    let t = table();
    let mut sink = Log::default();
    let r = bridge.apply(
        &t,
        &mut sink,
        &ctx(true),
        &[Action::Command("file.save".into())],
    );
    assert!(matches!(r[0].1, CommandResult::Disabled));
    assert!(sink.0.is_empty());
}

#[test]
fn the_registry_adapter_checks_existence_and_grants_and_runs_commands() {
    let mut registry = Registry::<i64>::new();
    let spec = |id: &str, tier| {
        CommandSpec::new(
            id,
            "a command",
            tier,
            Schema::Object(vec![]),
            Schema::Int,
            Value::Struct(vec![]),
        )
    };
    registry
        .register(spec("file.save", Tier::Edit), |n, _| {
            *n += 1;
            Ok(Done::new(Value::Int(*n)))
        })
        .unwrap();
    registry
        .register(spec("project.delete", Tier::Dangerous), |_, _| {
            Ok(Done::new(Value::Int(0)))
        })
        .unwrap();
    let mut commands = Dispatcher::new(registry, HostKind::Editor);
    let me = Actor::person("ana").unwrap();
    commands.set_grants(&me, Grants::read_only().with(Tier::Edit));
    let mut t = table();
    t.add(CommandInfo::new("project.delete", "cmd.project.delete"));
    {
        let catalog = RegistryCatalog::new(&commands, &me, &t);
        let c = ctx(false);
        assert_eq!(catalog.availability("file.save", &c), Availability::Enabled);
        assert_eq!(
            catalog.availability("project.delete", &c),
            Availability::Disabled
        );
        assert_eq!(catalog.availability("edit.undo", &c), Availability::Unknown);
        assert_eq!(
            catalog.availability("file.save", &ctx(true)),
            Availability::Disabled
        );
        assert_eq!(
            catalog.info("file.save").unwrap().title_key,
            "cmd.file.save"
        );
    }
    let mut state = 10;
    let mut sink = RegistrySink::new(&mut commands, &mut state, &me);
    sink.run("file.save", &Value::Struct(vec![])).unwrap();
    assert!(sink.run("no.such", &Value::Struct(vec![])).is_err());
    assert_eq!(state, 11);
}

#[test]
fn the_registry_supplies_presentation_and_the_table_only_overrides() {
    let mut registry = Registry::<i64>::new();
    let done = |_: &mut i64, _: &Value| Ok(Done::new(Value::Int(0)));
    let save = spec("file.save", Tier::Edit)
        .title("cmd.file.save")
        .icon("save")
        .shortcut("Ctrl+S")
        .when("!play")
        .category("file");
    registry.register(save, done).unwrap();
    registry
        .register(spec("file.open", Tier::Read).icon("open"), done)
        .unwrap();
    registry
        .register(spec("file.bad", Tier::Read).when("((("), done)
        .unwrap();
    registry
        .register(spec("file.plain", Tier::Read), done)
        .unwrap();
    let mut commands = Dispatcher::new(registry, HostKind::Editor);
    let me = Actor::person("ana").unwrap();
    commands.set_grants(&me, Grants::read_only().with(Tier::Edit));
    let none = CommandTable::new();
    let catalog = RegistryCatalog::new(&commands, &me, &none);
    let mut want = CommandInfo::new("file.save", "cmd.file.save");
    want.icon = Some("save".into());
    want.shortcut = Some("Ctrl+S".into());
    want.when = Some(When::parse("!play").unwrap());
    want.category = Some("file".into());
    assert_eq!(catalog.info("file.save"), Some(&want));
    assert_eq!(
        catalog.availability("file.save", &ctx(false)),
        Availability::Enabled
    );
    assert_eq!(
        catalog.availability("file.save", &ctx(true)),
        Availability::Disabled
    );
    let open = catalog.info("file.open").unwrap();
    assert_eq!(open.title_key, "cmd.file.open", "the default key");
    assert_eq!(open.icon.as_deref(), Some("open"));
    assert_eq!((open.when.clone(), open.category.clone()), (None, None));
    assert_eq!(catalog.info("file.plain"), None);
    assert_eq!(
        catalog.availability("file.plain", &ctx(true)),
        Availability::Enabled
    );
    // A `when` that does not read never enables its command.
    assert_eq!(catalog.info("file.bad"), None);
    assert_eq!(
        catalog.availability("file.bad", &ctx(false)),
        Availability::Disabled
    );
    let bad: Vec<&str> = catalog.unreadable().iter().map(String::as_str).collect();
    assert_eq!(bad, ["file.bad"]);

    let mut over = CommandTable::new();
    let mut remap = CommandInfo::new("file.save", "cmd.custom.save");
    remap.shortcut = Some("Ctrl+Alt+S".into());
    over.add(remap.clone());
    over.add(CommandInfo::new("file.bad", "cmd.file.bad"));
    over.add(CommandInfo::new("not.registered", "cmd.none"));
    let catalog = RegistryCatalog::new(&commands, &me, &over);
    assert_eq!(catalog.info("file.save"), Some(&remap), "the whole entry");
    assert_eq!(
        catalog.availability("file.save", &ctx(true)),
        Availability::Enabled
    );
    assert_eq!(
        catalog.availability("file.bad", &ctx(true)),
        Availability::Enabled
    );
    assert!(catalog.unreadable().is_empty());
    assert_eq!(
        catalog.info("file.open").unwrap().title_key,
        "cmd.file.open"
    );
    assert_eq!(
        catalog.availability("not.registered", &ctx(false)),
        Availability::Unknown
    );
}

#[test]
fn the_default_shortcuts_the_scene_commands_register_are_chords() {
    // The texts `atlas-project` registers (it cannot depend on this crate to check them).
    for text in ["Ctrl+D", "Delete", "F2", "Ctrl+Shift+Z"] {
        super::chord::Sequence::parse(text).unwrap_or_else(|e| panic!("{text}: {e}"));
    }
}

fn spec(id: &str, tier: Tier) -> CommandSpec {
    CommandSpec::new(
        id,
        "A command",
        tier,
        Schema::Object(vec![]),
        Schema::Int,
        Value::Struct(vec![]),
    )
}
