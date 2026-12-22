//! The project commands of the registry (`project.create`, `project.check`, `project.build`)
//! give what `atlas new`, `atlas check` and `atlas build` give: one library entry each.

use atlas_command::{Actor, Detail, Dispatcher, Grants, HostKind, Registry, Request, Tier};
use atlas_project::ProjectHost;
use atlas_reflect::Value;

use crate::testutil::Scratch;
use crate::{execute, register_project_commands};

fn args(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

fn text(s: &str) -> Value {
    Value::Str(s.to_owned())
}

/// A dispatcher with the engine's project commands and these, every tier granted.
fn dispatcher() -> Dispatcher<ProjectHost> {
    let mut registry = Registry::new();
    atlas_project::register(&mut registry).unwrap();
    register_project_commands(&mut registry).unwrap();
    let mut dispatcher = Dispatcher::new(registry, HostKind::Headless);
    dispatcher.set_default_grants(Grants::all());
    dispatcher
}

fn run(d: &mut Dispatcher<ProjectHost>, host: &mut ProjectHost, id: &str, args: Value) -> Value {
    let ana = Actor::person("ana").unwrap();
    d.run(host, &ana, &Request::new(id, args)).unwrap().value
}

fn open(d: &mut Dispatcher<ProjectHost>, host: &mut ProjectHost, dir: &std::path::Path) {
    let path = Value::Struct(vec![("path".into(), text(&dir.to_string_lossy()))]);
    run(d, host, "project.open", path);
}

fn none() -> Value {
    Value::Struct(Vec::new())
}

/// The `(code, path, message, hint)` of each entry of a check's `diagnostics`.
fn diagnostics(value: &Value) -> Vec<(String, String, String, String)> {
    let Some(Value::List(items)) = value.field("diagnostics") else {
        return Vec::new();
    };
    let get = |item: &Value, name: &str| match item.field(name) {
        Some(Value::Str(s)) => s.clone(),
        other => format!("{other:?}"),
    };
    items
        .iter()
        .map(|item| {
            (
                get(item, "code"),
                get(item, "path"),
                get(item, "message"),
                get(item, "hint"),
            )
        })
        .collect()
}

#[test]
fn project_commands_have_their_tiers() {
    let d = dispatcher();
    let found: Vec<(String, Tier, bool)> = ["project.build", "project.check", "project.create"]
        .iter()
        .map(|id| {
            let hit = d.find(id, Detail::Names, 1);
            assert_eq!(hit[0].id, *id);
            (hit[0].id.clone(), hit[0].tier, hit[0].remote)
        })
        .collect();
    assert_eq!(
        found,
        vec![
            ("project.build".to_owned(), Tier::Run, true),
            ("project.check".to_owned(), Tier::Read, true),
            ("project.create".to_owned(), Tier::Edit, true),
        ]
    );
}

/// The id of the projects two hosts make alike.
const ID: &str = "game-0123456789abcdef";

/// `project.create` without an id answers the one it drew, so the same command with that id makes
/// the same project again; a bad one is refused and writes nothing.
#[test]
fn project_create_says_its_id_and_a_replay_with_it_makes_the_same_project() {
    let (first, again) = (Scratch::new(), Scratch::new());
    let mut d = dispatcher();
    let mut host = ProjectHost::default();
    let create = |scratch: &Scratch, id: Option<Value>| {
        let path = scratch.path().join("game");
        let mut fields = vec![("path".into(), text(&path.to_string_lossy()))];
        fields.extend(id.map(|id| ("id".into(), id)));
        Value::Struct(fields)
    };
    let made = run(&mut d, &mut host, "project.create", create(&first, None));
    let id = made.field("id").cloned().unwrap();
    assert!(
        matches!(&id, Value::Str(id) if id.starts_with("game-")),
        "{id:?}"
    );
    let same = run(
        &mut d,
        &mut host,
        "project.create",
        create(&again, Some(id)),
    );
    assert_eq!(same.field("id"), made.field("id"));
    assert_eq!(first.snapshot(), again.snapshot());
    let other = Scratch::new();
    let ana = Actor::person("ana").unwrap();
    let request = Request::new("project.create", create(&other, Some(text("../saves"))));
    let refused = d.run(&mut host, &ana, &request).unwrap_err();
    assert_eq!(refused.code().to_string(), "ATL-PROJECT-0001");
    assert!(other.snapshot().is_empty());
}

#[test]
fn project_create_from_template_matches_atlas_new() {
    let by_command = Scratch::new();
    let by_cli = Scratch::new();
    let mut d = dispatcher();
    let mut host = ProjectHost::default();
    for (template, flags) in [("data", &[][..]), ("native", &["--template", "native"][..])] {
        let folder = format!("game-{template}");
        let target = by_command.path().join(&folder);
        let made = run(
            &mut d,
            &mut host,
            "project.create",
            Value::Struct(vec![
                ("path".into(), text(&target.to_string_lossy())),
                ("template".into(), text(template)),
                ("id".into(), text(ID)),
            ]),
        );
        assert_eq!(made.field("name"), Some(&text(&folder)));
        assert_eq!(made.field("id"), Some(&text(ID)));
        assert_eq!(made.field("template"), Some(&text(template)));
        let mut line = vec!["new", folder.as_str(), "--id", ID];
        line.extend_from_slice(flags);
        let cli = execute(&args(&line), by_cli.path());
        assert_eq!(cli.code, 0, "{:?}", cli.stderr);
    }
    assert_eq!(by_command.snapshot(), by_cli.snapshot());
    // An unknown template and an existing project are refused with their codes.
    let ana = Actor::person("ana").unwrap();
    let request = |path: &str, template: &str| {
        Request::new(
            "project.create",
            Value::Struct(vec![
                ("path".into(), text(path)),
                ("template".into(), text(template)),
            ]),
        )
    };
    let elsewhere = by_command.path().join("other");
    let unknown = d
        .run(
            &mut host,
            &ana,
            &request(&elsewhere.to_string_lossy(), "blank"),
        )
        .unwrap_err();
    assert_eq!(unknown.code().to_string(), "ATL-CLI-0004");
    assert!(!elsewhere.exists());
    let again = by_command.path().join("game-data");
    let twice = d
        .run(&mut host, &ana, &request(&again.to_string_lossy(), "data"))
        .unwrap_err();
    assert_eq!(twice.code().to_string(), "ATL-PROJECT-0008");
}

#[test]
fn project_check_lists_coded_diagnostics() {
    let scratch = Scratch::new();
    assert_eq!(execute(&args(&["new", "game"]), scratch.path()).code, 0);
    let dir = scratch.path().join("game");
    let mut d = dispatcher();
    let mut host = ProjectHost::default();
    open(&mut d, &mut host, &dir);
    let clean = run(&mut d, &mut host, "project.check", none());
    assert_eq!(clean.field("ok"), Some(&Value::Bool(true)));
    assert!(diagnostics(&clean).is_empty());
    scratch.write("game/scenes/broken.atl", "//! atlas scene 1\n{ a: }\n");
    scratch.write(
        "game/scenes/twice.atl",
        "//! atlas scene 1\n{ id: \"x\", id: \"y\" }\n",
    );
    let checked = run(&mut d, &mut host, "project.check", none());
    assert_eq!(checked.field("ok"), Some(&Value::Bool(false)));
    let found = diagnostics(&checked);
    assert!(found.len() >= 2, "{found:?}");
    for (code, path, message, _) in &found {
        assert!(code.starts_with("ATL-") && code.len() > 8, "{code}");
        assert!(message.starts_with(code.as_str()), "{message}");
        assert!(path.starts_with("scenes/"), "{path}");
    }
    // The same lines as `atlas check`, in the same order, hints as its `fix:` lines.
    let cli = execute(&args(&["check", "game"]), scratch.path());
    assert_eq!(cli.code, 1);
    let mut lines = Vec::new();
    for (_, path, message, hint) in &found {
        lines.push(format!("error: {path}: {message}"));
        if !hint.is_empty() {
            lines.push(format!("  fix: {hint}"));
        }
    }
    let errors: Vec<String> = cli
        .stdout
        .iter()
        .filter(|l| l.starts_with("error: ") || l.starts_with("  fix: "))
        .cloned()
        .collect();
    assert_eq!(lines, errors);
    // Nothing open: refused with the code of the session.
    let mut closed = ProjectHost::default();
    let ana = Actor::person("ana").unwrap();
    let error = d
        .run(&mut closed, &ana, &Request::new("project.check", none()))
        .unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-PROJECT-0006");
}

#[test]
fn project_build_matches_atlas_build() {
    // Two copies of one project (the same folder name in two places).
    let scratch = Scratch::new();
    for side in ["a", "b"] {
        scratch.write(&format!("{side}/.keep"), "");
        let side_dir = scratch.path().join(side);
        assert_eq!(
            execute(&args(&["new", "game", "--id", ID]), &side_dir).code,
            0
        );
        scratch.write(
            &format!("{side}/game/scenes/extra.atl"),
            "//! atlas scene 1\n{ entities: [] }\n",
        );
    }
    let mut d = dispatcher();
    let mut host = ProjectHost::default();
    open(&mut d, &mut host, &scratch.path().join("a/game"));
    let built = run(&mut d, &mut host, "project.build", none());
    assert_eq!(built.field("ok"), Some(&Value::Bool(true)));
    let cli = execute(&args(&["build", "game"]), &scratch.path().join("b"));
    assert_eq!(cli.code, 0, "{:?}", cli.stdout);
    let manifest = |side: &str| scratch.read(&format!("{side}/game/.atlas/build/manifest.txt"));
    assert_eq!(manifest("a"), manifest("b"));
    let Some(Value::Int(documents)) = built.field("documents") else {
        panic!("no documents in {built:?}");
    };
    assert!(
        cli.stdout
            .last()
            .unwrap()
            .contains(&format!("{documents} documents")),
        "{:?}",
        cli.stdout
    );
    assert_eq!(built.field("built"), Some(&Value::Int(*documents)));
    // A second build answers every document from the cache.
    let again = run(&mut d, &mut host, "project.build", none());
    assert_eq!(again.field("cached"), Some(&Value::Int(*documents)));
}

/// An installed engine holds no source: a native project says so instead of naming the folder of
/// the machine that built it (L-cli-39).
#[test]
fn a_native_project_without_the_engine_source_is_refused_before_anything_is_written() {
    let scratch = Scratch::new();
    let gone = scratch.path().join("gone");
    for built in [None, gone.to_str()] {
        let error = crate::project_commands::engine_source(built).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-CLI-0009", "{error}");
        assert!(!error.to_string().contains("gone"), "{error}");
    }
    let source = crate::project_commands::engine_source(crate::project_commands::BUILT_FROM);
    assert!(source.unwrap().join("Cargo.toml").is_file());
    assert!(
        crate::project_commands::built_from(true).is_none(),
        "a release names no folder"
    );
}
