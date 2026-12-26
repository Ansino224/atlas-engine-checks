//! The settings commands (CN-2): one catalogue, one undo step, the project's document only.

use std::collections::BTreeSet;

use atlas_config::Configurable;
use atlas_reflect::Value;

use crate::scene_rig::{code, obj, text, Rig};
use crate::{settings_catalogue, settings_markdown, MANIFEST_FILE};

const FILE: &str = "settings.atl";

fn floats(items: &[f64]) -> Value {
    Value::List(items.iter().copied().map(Value::Float).collect())
}

/// A rig whose settings file holds `settings` (no file when `None`).
fn rig(settings: Option<&str>) -> Rig {
    let rig = Rig::new();
    if let Some(body) = settings {
        std::fs::write(
            rig.dir.path().join(FILE),
            format!("//! atlas settings 1\n{body}\n"),
        )
        .unwrap();
    }
    rig
}

/// The settings file after its header line, or `None` when there is none.
fn body(rig: &Rig) -> Option<String> {
    let all = std::fs::read_to_string(rig.dir.path().join(FILE)).ok()?;
    let body = all.strip_prefix("//! atlas settings 1\n").unwrap();
    Some(body.trim_end().to_owned())
}

/// The body without spaces, line ends and trailing commas, to compare what is written and not its
/// layout.
fn flat(rig: &Rig) -> String {
    let body: String = body(rig).unwrap().split_whitespace().collect();
    body.replace(",}", "}")
}

fn set(rig: &mut Rig, key: &str, value: Value) -> crate::scene_rig::Res {
    rig.run("settings.set", &[("key", text(key)), ("value", value)])
}

fn on(rig: &mut Rig, command: &str, key: &str) -> crate::scene_rig::Res {
    rig.run(command, &[("key", text(key))])
}

fn field(done: &crate::scene_rig::Res, name: &str) -> Value {
    done.as_ref().unwrap().value.field(name).unwrap().clone()
}

fn undo(rig: &mut Rig, done: &crate::scene_rig::Res) -> String {
    let id = done.as_ref().unwrap().undo.clone().expect("an undo step");
    let ana = rig.ana.clone();
    code(&rig.undo(&ana, &id))
}

/// Every file of the project but the settings and the session's own state, with its bytes.
fn others(rig: &Rig) -> Vec<(String, Vec<u8>)> {
    [MANIFEST_FILE, crate::scene_rig::SCENE_PATH]
        .iter()
        .map(|f| {
            (
                (*f).to_owned(),
                std::fs::read(rig.dir.path().join(f)).unwrap(),
            )
        })
        .collect()
}

#[test]
fn catalogue_holds_every_shipped_system() {
    let catalogue = settings_catalogue().unwrap();
    let systems = [
        crate::ProjectFeedback::specs(),
        crate::ProjectSolver::specs(),
    ];
    for spec in systems.into_iter().flatten() {
        assert!(catalogue.spec(spec.key()).is_some(), "{}", spec.key());
    }
    // Of the boot parameters and the collision world's, only those a run reads (RN-2).
    let boot = atlas_config::boot_specs().into_iter();
    let collision = atlas_collision::CollisionSettings::specs().into_iter();
    let shared: Vec<String> = boot
        .chain(collision)
        .map(|spec| spec.key().to_owned())
        .filter(|key| catalogue.spec(key).is_some())
        .collect();
    let read = [
        "boot.rate_hz",
        "boot.seed",
        "boot.threads",
        "collision.layer_names",
        "collision.response",
    ];
    assert_eq!(shared, read);
    // The other keys the readers of this crate take from the settings document.
    for key in [
        "audio.preload",
        "format.max_values",
        "input.map",
        "pack.include",
        "physics.backend",
        "physics.bounds",
        "physics.gravity",
        "physics.kill_height",
        "profile.budgets",
        "render.aa.mode",
        "render.layer_names",
        "render.post.ao",
        "render.scale",
        "render.shadow.contact",
        "render.shadow.contact.steps",
        "render.shadow.directional.cascades",
        "render.shadow.filter",
        "reports.keep",
        "reports.log_every_run",
        "saves.kinds",
        "saves.max_mib",
        "scripts.files",
        "watchdog.seconds",
    ] {
        let spec = catalogue.spec(key).unwrap_or_else(|| panic!("no {key}"));
        assert!(!spec.description().is_empty(), "{key}");
    }
    assert!(
        catalogue.specs().all(|s| !s.key().starts_with("studio.")),
        "the Studio's settings are not the project's"
    );
}

/// The reference text is the catalogue's, with the kind of the keys that are not scalars.
#[test]
fn the_reference_shows_the_kind_of_every_key() {
    let catalogue = settings_catalogue().unwrap();
    let page = settings_markdown(&catalogue);
    let row = |key: &str| {
        page.lines()
            .find(|l| l.starts_with(&format!("| `{key}` |")))
            .unwrap_or_else(|| panic!("no row of {key}"))
            .to_owned()
    };
    assert!(
        row("physics.gravity").starts_with("| `physics.gravity` | list | `[0.0, -9.81, 0.0]` |")
    );
    assert!(row("physics.kill_height").starts_with("| `physics.kill_height` | float | `` |"));
    assert!(row("profile.budgets").starts_with("| `profile.budgets` | table | `{}` |"));
    assert!(row("audio.preload").starts_with("| `audio.preload` | list | `[]` |"));
    assert!(row("physics.backend").starts_with("| `physics.backend` | text | `rapier` | rapier |"));
    assert!(row("reports.keep").starts_with("| `reports.keep` | integer | `20` | 1 to 1000 |"));
    assert!(page.ends_with("|\n") && !page.ends_with("\n\n"));
    assert_eq!(
        page.lines().filter(|l| l.starts_with("| `")).count(),
        catalogue.specs().count()
    );
}

/// The default the catalogue declares is the value a project without settings runs with, and
/// the document that states it reads.
#[test]
fn every_default_is_the_one_the_readers_use() {
    let empty = "//! atlas settings 1\n{}";
    let physics = crate::physics_settings_of(FILE, empty).unwrap();
    let render = crate::render_settings_of(FILE, empty).unwrap();
    let mut rig = rig(None);
    let mut stated = 0;
    for spec in settings_catalogue().unwrap().specs() {
        let key = spec.key();
        let value = field(&on(&mut rig, "settings.get", key), "value");
        if !matches!(value, Value::Null) {
            assert_eq!(code(&set(&mut rig, key, value)), "ok", "{key}");
            stated += 1;
        }
    }
    assert!(stated > 30, "{stated}");
    let all = std::fs::read_to_string(rig.dir.path().join(FILE)).unwrap();
    assert_eq!(crate::physics_settings_of(FILE, &all).unwrap(), physics);
    assert_eq!(crate::render_settings_of(FILE, &all).unwrap(), render);
    assert_eq!(
        crate::report_settings_of(FILE, &all).unwrap(),
        crate::ProjectReports::default()
    );
    assert_eq!(
        crate::feedback_settings_of(FILE, &all).unwrap(),
        crate::ProjectFeedback::default()
    );
    assert_eq!(
        crate::format_limits_of(FILE, &all).unwrap(),
        atlas_format::Limits::project()
    );
}

#[test]
fn set_writes_the_project_document_only() {
    let mut rig = rig(Some(
        "{\n  // The moon.\n  physics: { substeps: 4 }, // soft\n}",
    ));
    let before = others(&rig);
    let done = set(
        &mut rig,
        "physics.gravity",
        Value::List(vec![Value::Int(0), Value::Float(-1.62), Value::Int(0)]),
    );
    assert_eq!(field(&done, "key"), text("physics.gravity"));
    assert_eq!(field(&done, "layer"), text("project"));
    let body = body(&rig).unwrap();
    assert!(
        body.contains("// The moon.") && body.contains("// soft"),
        "{body}"
    );
    let all = std::fs::read_to_string(rig.dir.path().join(FILE)).unwrap();
    let read = crate::physics_settings_of(FILE, &all).unwrap();
    assert_eq!((read.gravity, read.solver.substeps), ([0.0, -1.62, 0.0], 4));
    assert_eq!(others(&rig), before, "no other file changes");
    let left: BTreeSet<String> = std::fs::read_dir(rig.dir.path().join(".atlas"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(left.iter().all(|f| f.starts_with("session.")), "{left:?}");
}

#[test]
fn set_makes_the_sections_and_the_file_it_needs() {
    let mut rig = rig(None);
    let done = set(
        &mut rig,
        "render.shadow.directional.cascades",
        Value::Int(2),
    );
    assert_eq!(flat(&rig), "{render:{shadow:{directional:{cascades:2}}}}");
    // A second key goes into the section that is there; a whole number fits a float key.
    set(
        &mut rig,
        "render.shadow.directional.distance",
        Value::Int(80),
    )
    .unwrap();
    assert_eq!(
        flat(&rig),
        "{render:{shadow:{directional:{cascades:2,distance:80.0}}}}"
    );
    assert_eq!(
        undo(&mut rig, &done),
        "ATL-CMD-0011",
        "only the latest step"
    );
}

#[test]
fn set_is_one_undo_step_restoring_the_bytes() {
    let body_before = "{\n  physics: { gravity: [0, -9.81, 0], }, // Earth\r\n}";
    let mut rig = rig(Some(body_before));
    let path = rig.dir.path().join(FILE);
    let before = std::fs::read(&path).unwrap();
    let first = set(&mut rig, "physics.gravity", floats(&[0.0, -1.62, 0.0]));
    let middle = std::fs::read(&path).unwrap();
    assert_ne!(middle, before);
    let second = on(&mut rig, "settings.reset", "physics.gravity");
    assert_ne!(std::fs::read(&path).unwrap(), middle);
    assert_eq!(undo(&mut rig, &second), "ok");
    assert_eq!(std::fs::read(&path).unwrap(), middle);
    assert_eq!(undo(&mut rig, &first), "ok");
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn undo_of_the_first_set_removes_the_file_it_made() {
    let mut rig = rig(None);
    let done = set(&mut rig, "reports.keep", Value::Int(5));
    assert!(body(&rig).is_some());
    assert_eq!(undo(&mut rig, &done), "ok");
    assert_eq!(body(&rig), None);
}

/// Undo takes back its own change only; a later change of the same place refuses it and the
/// step stays.
#[test]
fn undo_keeps_what_another_hand_changed_since() {
    let mut rig = rig(Some(
        "{\n  reports: { keep: 5 },\n  watchdog: { seconds: 2.0 },\n}",
    ));
    let done = set(&mut rig, "reports.keep", Value::Int(9));
    let bob = rig.bob.clone();
    let args = [("key", text("watchdog.seconds")), ("value", Value::Int(7))];
    rig.run_as(&bob, "settings.set", &args).unwrap();
    assert_eq!(undo(&mut rig, &done), "ok");
    assert_eq!(flat(&rig), "{reports:{keep:5},watchdog:{seconds:7.0}}");

    let done = set(&mut rig, "reports.keep", Value::Int(9));
    let args = [("key", text("reports.keep")), ("value", Value::Int(11))];
    let theirs = rig.run_as(&bob, "settings.set", &args);
    let held = body(&rig);
    assert_eq!(undo(&mut rig, &done), "ATL-PROJECT-0015");
    assert_eq!(body(&rig), held, "a refused undo writes nothing");
    rig.undo(&bob, &theirs.unwrap().undo.unwrap()).unwrap();
    assert_eq!(undo(&mut rig, &done), "ok", "the step was kept");
    assert_eq!(flat(&rig), "{reports:{keep:5},watchdog:{seconds:7.0}}");
}

#[test]
fn reset_takes_the_key_out_and_the_default_decides() {
    let mut rig = rig(Some("{ reports: { keep: 5 }, watchdog: { seconds: 2.0 } }"));
    let done = on(&mut rig, "settings.reset", "reports.keep");
    assert_eq!(field(&done, "value"), Value::Int(20));
    assert_eq!(field(&done, "layer"), text("default"));
    assert_eq!(flat(&rig), "{reports:{},watchdog:{seconds:2.0}}");
    // A key that is not set changes nothing, and does not make a file.
    let held = body(&rig);
    let again = on(&mut rig, "settings.reset", "reports.keep");
    assert_eq!(field(&again, "layer"), text("default"));
    assert_eq!(body(&rig), held);
    let mut bare = self::rig(None);
    on(&mut bare, "settings.reset", "reports.keep").unwrap();
    assert_eq!(body(&bare), None);
}

#[test]
fn read_only_and_out_of_range_are_refused() {
    let mut rig = rig(Some("{ reports: { keep: 5 } }"));
    let held = body(&rig);
    for (key, value, want) in [
        ("physics.substeps", Value::Int(65), "ATL-CFG-0003"),
        ("physics.substeps", text("four"), "ATL-CFG-0002"),
        ("physics.substeps", floats(&[4.0]), "ATL-CFG-0002"),
        ("runtime.crash_watcher", Value::Int(1), "ATL-CFG-0002"),
        ("render.aa.mode", text("best"), "ATL-CFG-0004"),
        ("physics.backend", text("other"), "ATL-CFG-0004"),
        ("no.such_key", Value::Int(1), "ATL-CFG-0001"),
        ("physics", Value::Int(1), "ATL-CFG-0001"),
        // What only the reader of the section knows.
        ("render.aa.msaa_samples", Value::Int(3), "ATL-PROJECT-0028"),
        ("watchdog.seconds", Value::Float(0.05), "ATL-PROJECT-0027"),
        ("physics.gravity", floats(&[0.0, 1.0]), "ATL-PROJECT-0025"),
        ("physics.kill_height", text("low"), "ATL-PROJECT-0025"),
        ("feedback.repository", text("nobody"), "ATL-PROJECT-0030"),
        ("input.map", text(""), "ATL-PROJECT-0024"),
        ("saves.kinds", text(""), "ATL-PROJECT-0054"),
        ("saves.max_mib", Value::Int(4097), "ATL-CFG-0003"),
        ("audio.preload", text("hit.wav"), "ATL-PROJECT-0034"),
        ("pack.include", text("*"), "ATL-PROJECT-0037"),
        ("scripts.files", text("a.as"), "ATL-PROJECT-0026"),
        ("profile.budgets", Value::Int(1), "ATL-PROJECT-0023"),
        ("collision.response", text("a:b=bounce"), "ATL-PROJECT-0025"),
        ("collision.layer_names", text("a, a"), "ATL-PROJECT-0025"),
    ] {
        assert_eq!(code(&set(&mut rig, key, value)), want, "{key}");
    }
    assert_eq!(body(&rig), held, "a refused value writes nothing");
    // No shipped key is read-only yet: the command gives the catalogue's own refusal.
    let locked = atlas_config::Spec::new("engine.build", 7_i64).read_only();
    let catalogue = atlas_config::Config::new(vec![locked]).unwrap();
    for value in [Some(&Value::Int(8)), None] {
        let text = "//! atlas settings 1\n{}\n";
        let refused =
            crate::settings_commands::changed(&catalogue, FILE, text, "engine.build", value);
        assert_eq!(refused.unwrap_err().code().to_string(), "ATL-CFG-0011");
    }
}

/// A value that only conflicts with another key of its section is refused too, and a change
/// that repairs a damaged section is not refused for what is still wrong elsewhere in it.
#[test]
fn a_damaged_section_can_be_repaired_key_by_key() {
    let mut rig = rig(Some(
        "{ render: { scale: 9, shadow: { filter: \"soft\", directional: { distance: 12 } } } }",
    ));
    assert_eq!(
        code(&on(&mut rig, "settings.get", "render.scale")),
        "ATL-CFG-0003"
    );
    assert_eq!(code(&on(&mut rig, "settings.reset", "render.scale")), "ok");
    assert_eq!(
        code(&set(&mut rig, "render.shadow.filter", text("hard"))),
        "ok"
    );
    let first_far = "render.shadow.directional.first_far";
    assert_eq!(
        code(&set(&mut rig, first_far, Value::Int(12))),
        "ATL-PROJECT-0028"
    );
    assert_eq!(code(&set(&mut rig, first_far, Value::Int(5))), "ok");

    let mut both = self::rig(Some(
        "{ reports: { keep: 0 }, physics: { backend: \"x\", gravity: 1 } }",
    ));
    // `physics` has two faults: either can go first, and the one left still refuses a bad value.
    assert_eq!(
        code(&set(&mut both, "physics.backend", text("rapier"))),
        "ok"
    );
    assert_eq!(
        code(&set(&mut both, "physics.gravity", text("down"))),
        "ATL-PROJECT-0025"
    );
    assert_eq!(
        code(&set(&mut both, "physics.gravity", floats(&[0.0, 0.0, 0.0]))),
        "ok"
    );

    let mut layers = self::rig(Some(
        "{ collision: { layer_names: \"a, a\", response: \"a:z=ignore\" } }",
    ));
    assert_eq!(
        code(&set(&mut layers, "collision.response", text("a:y=ignore"))),
        "ok",
        "its names are judged once the names are right"
    );
    assert_eq!(
        code(&set(&mut layers, "collision.layer_names", text("a, b"))),
        "ok"
    );
    let refused = set(&mut layers, "collision.response", text("a:c=ignore"));
    assert_eq!(code(&refused), "ATL-PROJECT-0025");
    let said = refused.unwrap_err().to_string();
    assert!(said.contains("`collision.response`"), "{said}");
    assert_eq!(
        code(&set(&mut layers, "collision.response", text("a:b=ignore"))),
        "ok"
    );
}

#[test]
fn editor_keys_are_refused_here() {
    let mut rig = rig(None);
    for key in ["editor.theme", "studio.snap.move"] {
        for command in ["settings.get", "settings.explain", "settings.reset"] {
            assert_eq!(
                code(&on(&mut rig, command, key)),
                "ATL-PROJECT-0046",
                "{command} {key}"
            );
        }
        assert_eq!(code(&set(&mut rig, key, Value::Int(1))), "ATL-PROJECT-0046");
    }
    assert_eq!(
        code(&on(&mut rig, "settings.get", "editorial.theme")),
        "ATL-CFG-0001"
    );
    assert_eq!(body(&rig), None);
}

/// A table is replaced whole; only `render.shadow.contact` has a switch inside.
#[test]
fn a_table_that_is_there_is_replaced_whole() {
    let mut rig = rig(Some("{ profile: { budgets: { frame: 2.0 } } }"));
    let done = set(
        &mut rig,
        "profile.budgets",
        obj(&[("ui", Value::Float(1.5))]),
    );
    assert_eq!(code(&done), "ok");
    assert_eq!(flat(&rig), "{profile:{budgets:{ui:1.5}}}");
    assert_eq!(
        code(&on(&mut rig, "settings.reset", "profile.budgets")),
        "ok"
    );
    assert_eq!(flat(&rig), "{profile:{}}");
}

/// A key no run can obey is no setting of a project (RN-2): it is refused when set or shown,
/// naming it and what to use, and one an old file still holds can be taken out.
#[test]
fn a_retired_key_is_refused_and_can_be_taken_out() {
    let mut rig = rig(Some("{ boot: { max_ticks: 30, rate_hz: 30 } }"));
    let held = body(&rig);
    for (key, value) in [
        ("boot.max_ticks", Value::Int(120)),
        ("collision.pair_reuse", Value::Bool(false)),
    ] {
        let refused = set(&mut rig, key, value);
        assert_eq!(code(&refused), "ATL-PROJECT-0047");
        let said = refused.unwrap_err().to_string();
        assert!(said.contains(&format!("`{key}`")), "{said}");
        for command in ["settings.get", "settings.explain"] {
            assert_eq!(code(&on(&mut rig, command, key)), "ATL-PROJECT-0047");
        }
    }
    assert_eq!(body(&rig), held);
    let reset = on(&mut rig, "settings.reset", "boot.max_ticks");
    assert_eq!(code(&reset), "ok");
    assert_eq!(flat(&rig), "{boot:{rate_hz:30}}");
    assert_eq!(undo(&mut rig, &reset), "ok");
    assert_eq!(body(&rig), held);
    // A key nobody ever declared is still the declaration's refusal.
    assert_eq!(
        code(&on(&mut rig, "settings.get", "boot.nothing")),
        "ATL-CFG-0001"
    );
}

/// Every key the commands show is one a run reads: no row says otherwise.
#[test]
fn the_list_of_unread_keys_is_empty() {
    let rows = match field(&rig(None).run("settings.list", &[]), "settings") {
        Value::List(rows) => rows,
        other => panic!("{other:?}"),
    };
    assert_eq!(rows.len(), settings_catalogue().unwrap().specs().count());
    for row in rows {
        let names: Vec<&str> = match &row {
            Value::Struct(fields) => fields.iter().map(|(name, _)| name.as_str()).collect(),
            other => panic!("{other:?}"),
        };
        assert_eq!(names, ["key", "value", "layer"], "{row:?}");
    }
}

/// The run values are settings like any other since a run reads them (RN-1).
#[test]
fn the_run_values_are_set_and_used() {
    let mut rig = rig(None);
    for (key, default, value, bad) in [
        ("boot.rate_hz", 60, 120, 481),
        ("boot.seed", 1, -7, i64::MAX),
        ("boot.threads", 0, 1, 257),
    ] {
        let shown = on(&mut rig, "settings.get", key);
        assert_eq!(field(&shown, "value"), Value::Int(default), "{key}");
        assert_eq!(code(&set(&mut rig, key, Value::Int(value))), "ok");
        let shown = on(&mut rig, "settings.get", key);
        assert_eq!(field(&shown, "value"), Value::Int(value), "{key}");
        let taken = code(&set(&mut rig, key, Value::Int(bad))) == "ok";
        assert_eq!(taken, key == "boot.seed", "{key} {bad}");
    }
}

/// What a value may be and when a change of it counts, without opening the reference page.
#[test]
fn explain_gives_the_range_the_choices_and_when_it_applies() {
    let mut rig = rig(None);
    let keep = on(&mut rig, "settings.explain", "reports.keep");
    assert_eq!(field(&keep, "range"), floats(&[1.0, 1000.0]));
    assert_eq!(field(&keep, "choices"), Value::List(Vec::new()));
    assert_eq!(field(&keep, "applies"), text("restart"));
    let backend = on(&mut rig, "settings.explain", "physics.backend");
    assert_eq!(field(&backend, "range"), Value::Null);
    assert_eq!(
        field(&backend, "choices"),
        Value::List(vec![text("rapier")])
    );
    let include = on(&mut rig, "settings.explain", "pack.include");
    assert_eq!(field(&include, "applies"), text("build"));
}

#[test]
fn explain_names_the_layer() {
    let mut rig = rig(Some("{ physics: { substeps: 4 } }"));
    let set_here = on(&mut rig, "settings.explain", "physics.substeps");
    assert_eq!(field(&set_here, "value"), Value::Int(4));
    assert_eq!(field(&set_here, "layer"), text("project"));
    assert_eq!(field(&set_here, "type"), text("integer"));
    assert_eq!(field(&set_here, "scope"), text("simulation"));
    assert_eq!(field(&set_here, "read_only"), Value::Bool(false));
    let layer = |name: &str, value: Value| obj(&[("layer", text(name)), ("value", value)]);
    assert_eq!(
        field(&set_here, "layers"),
        Value::List(vec![
            layer("project", Value::Int(4)),
            layer("default", Value::Int(10))
        ])
    );
    let plain = on(&mut rig, "settings.explain", "physics.gravity");
    assert_eq!(field(&plain, "layer"), text("default"));
    assert_eq!(field(&plain, "type"), text("list"));
    assert_eq!(field(&plain, "unit"), text("m/s^2"));
    assert_eq!(
        field(&plain, "layers"),
        Value::List(vec![layer("default", floats(&[0.0, -9.81, 0.0]))])
    );
    let Value::Str(doc) = field(&plain, "doc") else {
        panic!("no doc")
    };
    assert!(doc.contains("ravity"), "{doc}");
}

#[test]
fn list_gives_every_key_or_those_under_a_prefix() {
    let mut rig = rig(Some(
        "{ reports: { keep: 5 }, physics: { gravity: [0, 0, 0] } }",
    ));
    let rows = |done: &crate::scene_rig::Res| match field(done, "settings") {
        Value::List(rows) => rows,
        other => panic!("{other:?}"),
    };
    let all = rows(&rig.run("settings.list", &[]));
    assert_eq!(all.len(), settings_catalogue().unwrap().specs().count());
    let some = rows(&rig.run("settings.list", &[("prefix", text("reports."))]));
    let row = |key: &str, value: Value, layer: &str| {
        obj(&[("key", text(key)), ("value", value), ("layer", text(layer))])
    };
    let expected = vec![
        row("reports.keep", Value::Int(5), "project"),
        row("reports.log_every_run", Value::Bool(false), "default"),
    ];
    assert_eq!(some, expected);
    let project = all
        .iter()
        .filter(|r| r.field("layer") == Some(&text("project")));
    assert_eq!(project.count(), 2);
}

/// `render.shadow.contact` is a switch and a section at once: each form is read and written.
#[test]
fn the_contact_shadow_switch_lives_with_its_section() {
    const SWITCH: &str = "render.shadow.contact";
    let length = "render.shadow.contact.length";
    let mut rig = rig(Some("{ render: { shadow: { contact: false } } }"));
    assert_eq!(
        field(&on(&mut rig, "settings.get", SWITCH), "value"),
        Value::Bool(false)
    );
    // A number next to the switch makes the section and keeps the switch.
    set(&mut rig, length, Value::Float(0.5)).unwrap();
    assert_eq!(
        flat(&rig),
        "{render:{shadow:{contact:{on:false,length:0.5}}}}"
    );
    assert_eq!(
        field(&on(&mut rig, "settings.get", SWITCH), "value"),
        Value::Bool(false)
    );
    set(&mut rig, SWITCH, Value::Bool(true)).unwrap();
    assert_eq!(
        flat(&rig),
        "{render:{shadow:{contact:{on:true,length:0.5}}}}"
    );
    on(&mut rig, "settings.reset", SWITCH).unwrap();
    assert_eq!(flat(&rig), "{render:{shadow:{contact:{length:0.5}}}}");
    // A section without `on` turns them on: the file decides it, not the default.
    let read = on(&mut rig, "settings.get", SWITCH);
    assert_eq!(field(&read, "value"), Value::Bool(true));
    assert_eq!(field(&read, "layer"), text("project"));
    set(&mut rig, SWITCH, Value::Bool(false)).unwrap();
    assert_eq!(
        flat(&rig),
        "{render:{shadow:{contact:{length:0.5,on:false}}}}"
    );
}

/// The limit of the session follows `format.max_values`, so the next scene reads with it.
#[test]
fn a_new_document_limit_reaches_the_session() {
    let mut rig = rig(None);
    let before = rig.session().format_limits().max_items;
    let done = set(&mut rig, "format.max_values", Value::Int(1234));
    assert_eq!(rig.session().format_limits().max_items, 1234);
    assert_eq!(undo(&mut rig, &done), "ok");
    assert_eq!(rig.session().format_limits().max_items, before);
}

#[test]
fn a_dry_run_refuses_what_the_call_would_and_writes_nothing() {
    use atlas_command::Request;
    let mut rig = rig(None);
    let ana = rig.ana.clone();
    let mut dry = |key: &str, value: i64| {
        let args = obj(&[("key", text(key)), ("value", Value::Int(value))]);
        let request = Request {
            dry_run: true,
            ..Request::new("settings.set", args)
        };
        code(&rig.d.run(&mut rig.host, &ana, &request))
    };
    assert_eq!(dry("reports.keep", 0), "ATL-CFG-0003");
    assert_eq!(dry("editor.theme", 1), "ATL-PROJECT-0046");
    assert_eq!(dry("reports.keep", 7), "ok");
    assert_eq!(body(&rig), None);
}

/// The other commands refuse in a dry run what they refuse in the call, and nothing more.
#[test]
fn a_dry_run_of_each_command_judges_its_own_arguments() {
    use atlas_command::Request;
    let mut rig = rig(Some(
        "{ render: { shadow: { directional: { distance: 10, first_far: 5 } } } }",
    ));
    let ana = rig.ana.clone();
    let mut dry = |command: &str, args: &[(&str, Value)]| {
        let request = Request {
            dry_run: true,
            ..Request::new(command, obj(args))
        };
        code(&rig.d.run(&mut rig.host, &ana, &request))
    };
    // Without it the first cascade ends at its default of 10, past the distance.
    let first_far = ("key", text("render.shadow.directional.first_far"));
    let first_far = std::slice::from_ref(&first_far);
    assert_eq!(dry("settings.reset", first_far), "ATL-PROJECT-0028");
    assert_eq!(dry("settings.get", first_far), "ok");
    assert_eq!(dry("settings.list", &[]), "ok");
    let unknown = [("key", text("no.such_key"))];
    assert_eq!(dry("settings.explain", &unknown), "ATL-CFG-0001");
}

/// The example each command declares runs, and the one of `settings.set` is the moon's gravity.
#[test]
fn the_declared_examples_run() {
    use atlas_command::Request;
    let mut rig = rig(None);
    let ana = rig.ana.clone();
    let examples: Vec<(String, Value)> = rig
        .d
        .specs()
        .filter(|s| s.id.starts_with("settings."))
        .map(|s| (s.id.clone(), s.example.clone()))
        .collect();
    assert_eq!(examples.len(), 6, "with settings.mute (LOG-5)");
    for (id, example) in examples {
        let done = rig.d.run(&mut rig.host, &ana, &Request::new(&id, example));
        assert_eq!(code(&done), "ok", "{id}");
        if id == "settings.set" {
            assert_eq!(field(&done, "value"), floats(&[0.0, -1.62, 0.0]));
        }
    }
}

#[test]
fn without_a_project_every_settings_command_says_so() {
    let mut rig = rig(None);
    rig.host.session = None;
    for command in ["settings.get", "settings.explain", "settings.reset"] {
        assert_eq!(
            code(&on(&mut rig, command, "reports.keep")),
            "ATL-PROJECT-0006"
        );
    }
    assert_eq!(code(&rig.run("settings.list", &[])), "ATL-PROJECT-0006");
    assert_eq!(
        code(&set(&mut rig, "reports.keep", Value::Int(1))),
        "ATL-PROJECT-0006"
    );
}

/// A write that fails leaves the file as it was and no temporary file.
#[test]
fn a_failed_write_changes_nothing() {
    struct NoRename;
    impl crate::Fs for NoRename {
        fn write(&self, path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
            std::fs::write(path, bytes)
        }
        fn sync(&self, path: &std::path::Path) -> std::io::Result<()> {
            crate::StdFs.sync(path)
        }
        fn rename(&self, _: &std::path::Path, _: &std::path::Path) -> std::io::Result<()> {
            Err(std::io::Error::other("no"))
        }
    }
    let mut rig = rig(Some("{ reports: { keep: 5 } }"));
    let held = body(&rig);
    if let Some(session) = rig.host.session.as_mut() {
        session.fs = Box::new(NoRename);
    }
    assert_eq!(
        code(&set(&mut rig, "reports.keep", Value::Int(6))),
        "ATL-PROJECT-0005"
    );
    assert_eq!(body(&rig), held);
    assert!(!rig.dir.path().join(".atlas/settings.tmp").exists());
}

#[test]
fn a_change_beside_a_wrong_run_value_is_refused() {
    let text = "//! atlas settings 1\n{ boot: 60 }\n";
    let refused = crate::settings::check_section(FILE, text, "boot.seed").unwrap_err();
    assert!(refused.to_string().contains("`boot`"), "{refused}");
}
