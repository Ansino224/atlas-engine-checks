//! Sample programs, group d: domains asset, cli, core, determ, format, project and collab. The
//! table is in `samples.rs`.

// Clippy accepts a wildcard of `super` when the crate is built for tests, so the expectation holds only otherwise.
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the programs share the imports and helpers of the table file, and a list of 60 names would hide each program"
    )
)]
use super::*;

pub(super) fn cli_0001() -> AtlasError {
    parse_args(&["frobnicate".to_owned()])
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn cli_0002() -> AtlasError {
    let summary = Summary {
        documents: 12,
        failures: vec![(
            "scenes/arena.atl".to_owned(),
            "ATL-FORMAT-0019: identifier used twice".to_owned(),
        )],
        ..Summary::default()
    };
    summary.into_result().err().unwrap_or_else(unexpected)
}

pub(super) fn cli_0003() -> AtlasError {
    decode_table(
        "not an action table
",
    )
    .err()
    .unwrap_or_else(unexpected)
}

pub(super) fn cli_0004() -> AtlasError {
    // The template is checked before anything is written.
    create_from_template(std::path::Path::new("never-made"), "blank", None, None)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn cli_0006() -> AtlasError {
    // `atlas explain` checks the form of the code before it runs the explanation program.
    atlas_cli::explain::check_code("CLI-6")
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn format_0001() -> AtlasError {
    let text = "//! atlas config 1\n{ name \"ship\" }\n";
    format_parse("ship.atl", text, &FormatLimits::default())
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn format_0002() -> AtlasError {
    let text = "//! atlas config 1\n{ a: { b: { c: 1 } } }\n";
    let limits = FormatLimits {
        max_depth: 2,
        ..FormatLimits::default()
    };
    format_parse("ship.atl", text, &limits)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn format_0003() -> AtlasError {
    let text = "{ name: \"ship\" }\n";
    format_parse("ship.atl", text, &FormatLimits::default())
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn format_0004() -> AtlasError {
    let text = "//! atlas config 1\n{ speed: 1, speed: 2 }\n";
    format_parse("ship.atl", text, &FormatLimits::default())
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn format_0006() -> AtlasError {
    let text = "//! atlas config 1\n{ speed: 1.2.3 }\n";
    format_parse("ship.atl", text, &FormatLimits::default())
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn format_0007() -> AtlasError {
    let text = "//! atlas config 9\n{ speed: 1 }\n";
    let Ok(document) = format_parse("ship.atl", text, &FormatLimits::default()) else {
        return unexpected();
    };
    document
        .expect_version("ship.atl", 1)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn determ_0001() -> AtlasError {
    let text = "//! atlas config 1\n{ speed: 1 }\n";
    Golden::from_atl(text).err().unwrap_or_else(unexpected)
}

pub(super) fn core_0001() -> AtlasError {
    FixedTime::new(0).err().unwrap_or_else(unexpected)
}

pub(super) fn core_0018() -> AtlasError {
    struct Device;
    impl Module for Device {
        fn name(&self) -> &'static str {
            "device"
        }
        fn ready(&mut self, _ctx: &mut Context) -> Result<bool> {
            Ok(false)
        }
    }
    let built = AppBuilder::new()
        .ready_timeout(Duration::from_millis(5))
        .add_module(Device)
        .build();
    built.err().unwrap_or_else(unexpected)
}

pub(super) fn format_0011() -> AtlasError {
    join_path("units/ship.atl", "../../outside.atl")
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn format_0018() -> AtlasError {
    StableId::parse("sun").err().unwrap_or_else(unexpected)
}

pub(super) fn format_0019() -> AtlasError {
    let sun = || Value::Struct(vec![("id".to_owned(), Value::Str("ent_sun01".to_owned()))]);
    let scene = Value::Struct(vec![("a".to_owned(), sun()), ("b".to_owned(), sun())]);
    index_ids("main.scene.atl", &scene)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn format_0020() -> AtlasError {
    let target = Value::Struct(vec![("ref".to_owned(), Value::Str("ent_sun01".to_owned()))]);
    let scene = Value::Struct(vec![("look_at".to_owned(), target)]);
    check_references("main.scene.atl", &scene)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn format_0021() -> AtlasError {
    let files = MemorySource(
        [
            (
                "boids.atl".to_owned(),
                "//! atlas scene 1
{ count: 10 }
"
                .to_owned(),
            ),
            (
                "main.scene.atl".to_owned(),
                "//! atlas scene 1
{ flock: use \"boids.atl\" { cuont: 5 } }
"
                .to_owned(),
            ),
        ]
        .into(),
    );
    resolve(
        &files,
        "main.scene.atl",
        &FormatLimits::default(),
        &ComposeLimits::default(),
    )
    .err()
    .unwrap_or_else(unexpected)
}

pub(super) fn format_0015() -> AtlasError {
    let mut document = Document::new("unit", 1, Value::Struct(Vec::new()));
    Migrations::new()
        .migrate(&mut document, "unit.atl", 3)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn format_0016() -> AtlasError {
    let mut migrations = Migrations::new();
    let _ = migrations.add("unit", 1, |_| Ok(()));
    migrations
        .add("unit", 1, |_| Ok(()))
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn format_0005() -> AtlasError {
    #[derive(Default)]
    struct Arena {
        gravity: f64,
    }
    reflect!(Arena { gravity: f64 });
    #[derive(Default)]
    struct Planet {
        gravity: f64,
        mass: f64,
    }
    reflect!(Planet {
        gravity: f64,
        mass: f64
    });
    let document = Document::of("config", 1, &Arena::default());
    document
        .expect_schema::<Planet>("arena.atl")
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn format_0008() -> AtlasError {
    let document = Document::new("Not A Name", 1, Value::Null);
    to_text(&document).err().unwrap_or_else(unexpected)
}

pub(super) fn determ_0003() -> AtlasError {
    let build = |threads: usize| {
        let config = SimConfig {
            threads,
            ..SimConfig::default()
        };
        Simulation::new(config)
    };
    let registry = TypeRegistry::new();
    let script = |_: u64, _: &mut Simulation| Ok(());
    let Ok(now) = Golden::record("demo", &build, &registry, 1, 10, 5, &script) else {
        return unexpected();
    };
    check_golden(Path::new("no-such-golden.atl"), &now, GoldenMode::Verify)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn core_0002() -> AtlasError {
    #[derive(Default)]
    struct Position {
        x: f64,
    }
    reflect!(Position { x: f64 });
    atlas_reflect::get_path(&Position::default(), "y")
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn asset_0005() -> AtlasError {
    let folder = std::env::temp_dir().join("atlas-sample-asset-text");
    let made = std::fs::create_dir_all(&folder)
        .and_then(|()| std::fs::write(folder.join("noise.atl"), [0xff_u8, 0xfe, 0x00]));
    let (Ok(project), Ok(path)) = (
        made.map_err(|_| ())
            .and_then(|()| Project::open(&folder).map_err(|_| ())),
        ProjectPath::new("noise.atl"),
    ) else {
        return unexpected();
    };
    project.read(&path).err().unwrap_or_else(unexpected)
}

pub(super) fn format_0009() -> AtlasError {
    let document = Document::new("scene", 1, Value::Struct(Vec::new()));
    atlas_format::config_entries(&document, "main.scene.atl")
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn format_0010() -> AtlasError {
    let files = MemorySource(
        [
            (
                "a.atl".to_owned(),
                "//! atlas config 1\nextends \"b.atl\"\n{}\n".to_owned(),
            ),
            (
                "b.atl".to_owned(),
                "//! atlas config 1\nextends \"a.atl\"\n{}\n".to_owned(),
            ),
        ]
        .into(),
    );
    resolve(
        &files,
        "a.atl",
        &FormatLimits::default(),
        &ComposeLimits::default(),
    )
    .err()
    .unwrap_or_else(unexpected)
}

pub(super) fn format_0012() -> AtlasError {
    let mut fields = vec![("gravity".to_owned(), Value::Float(9.8))];
    let edit = atlas_format::Edit {
        path: vec!["drag".to_owned()],
        op: atlas_format::Op::Unset,
        span: Span::new("level.atl", 0, 0),
    };
    atlas_format::apply_edit(&mut fields, "level.atl", &edit)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn format_0013() -> AtlasError {
    let files = MemorySource(
        [
            ("base.atl".to_owned(), "//! atlas scene 1\n{}\n".to_owned()),
            (
                "paint.atl".to_owned(),
                "//! atlas material 1\nextends \"base.atl\"\n{}\n".to_owned(),
            ),
        ]
        .into(),
    );
    resolve(
        &files,
        "paint.atl",
        &FormatLimits::default(),
        &ComposeLimits::default(),
    )
    .err()
    .unwrap_or_else(unexpected)
}

pub(super) fn format_0014() -> AtlasError {
    let files = MemorySource(
        [(
            "level.atl".to_owned(),
            "//! atlas config 1\nextends \"base.atl\"\n{}\n".to_owned(),
        )]
        .into(),
    );
    resolve(
        &files,
        "level.atl",
        &FormatLimits::default(),
        &ComposeLimits::default(),
    )
    .err()
    .unwrap_or_else(unexpected)
}

fn create_door(rig: &mut programs_b::SceneRig) -> bool {
    rig.call(
        "ana",
        "scene.entity.create",
        &[("name", "Door"), ("id", "ent_doorx")],
    )
    .is_ok()
}

pub(super) fn project_0017() -> AtlasError {
    let Some(mut rig) = programs_b::SceneRig::new("0017", true) else {
        return unexpected();
    };
    if let Some(session) = rig.host.session.as_mut() {
        session.set_log_limit(1);
    }
    let made = ["A", "B", "C"].iter().all(|n| {
        rig.call("ana", "scene.entity.create", &[("name", n)])
            .is_ok()
    });
    if !made {
        return unexpected();
    }
    rig.call("ana", "scene.changes", &[("since", "0")])
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn project_0018() -> AtlasError {
    let Some(mut rig) = programs_b::SceneRig::new("0018", true) else {
        return unexpected();
    };
    if !create_door(&mut rig)
        || rig
            .call("ana", "scene.claim", &[("id", "ent_doorx"), ("ms", "5000")])
            .is_err()
    {
        return unexpected();
    }
    rig.call(
        "bob",
        "scene.entity.rename",
        &[("id", "ent_doorx"), ("name", "Gate")],
    )
    .err()
    .unwrap_or_else(unexpected)
}

pub(super) fn project_0019() -> AtlasError {
    let Some(mut rig) = programs_b::SceneRig::new("0019", true) else {
        return unexpected();
    };
    rig.call("ana", "scene.release", &[("id", "ent_doorx")])
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn project_0020() -> AtlasError {
    let Some(mut rig) = programs_b::SceneRig::new("0020", true) else {
        return unexpected();
    };
    rig.call("ana", "scene.redo", &[])
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn project_0033() -> AtlasError {
    // The clipboard holds a text that is not copied entities.
    let Some(mut rig) = programs_b::SceneRig::new("0033", true) else {
        return unexpected();
    };
    rig.call("ana", "scene.entity.paste", &[("text", "hello")])
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn project_0021() -> AtlasError {
    let Some(mut rig) = programs_b::SceneRig::new("0021", true) else {
        return unexpected();
    };
    if !create_door(&mut rig) {
        return unexpected();
    }
    rig.call(
        "ana",
        "scene.component.add",
        &[("id", "ent_doorx"), ("component", "Health")],
    )
    .err()
    .unwrap_or_else(unexpected)
}

pub(super) fn project_0022() -> AtlasError {
    // A settings document that sets the format limit to zero values.
    atlas_project::format_limits_of(
        "settings.atl",
        "//! atlas settings 1\n{ format: { max_values: 0 } }\n",
    )
    .err()
    .unwrap_or_else(unexpected)
}

pub(super) fn project_0023() -> AtlasError {
    // A settings document that gives the layout zone no time at all.
    atlas_project::profile_budgets_of(
        "settings.atl",
        "//! atlas settings 1
{ profile: { budgets: { ui: { layout: 0 } } } }
",
    )
    .err()
    .unwrap_or_else(unexpected)
}

pub(super) fn collab_0001() -> AtlasError {
    let Some(mut rig) = programs_b::SceneRig::new("c0001", true) else {
        return unexpected();
    };
    // The person claims the door; an agent's rename meets the person-wins rule.
    if !create_door(&mut rig)
        || rig
            .call(
                "person:studio",
                "scene.claim",
                &[("id", "ent_doorx"), ("ms", "5000")],
            )
            .is_err()
    {
        return unexpected();
    }
    rig.call(
        "ana",
        "scene.entity.rename",
        &[("id", "ent_doorx"), ("name", "Gate")],
    )
    .err()
    .unwrap_or_else(unexpected)
}

pub(super) fn collab_0002() -> AtlasError {
    let Some(mut rig) = programs_b::SceneRig::new("c0002", true) else {
        return unexpected();
    };
    // Bob read the scene at revision 0; Ana then made the door in revision 1.
    if !create_door(&mut rig) {
        return unexpected();
    }
    rig.call(
        "bob",
        "scene.entity.rename",
        &[("id", "ent_doorx"), ("name", "Gate"), ("expect_rev", "0")],
    )
    .err()
    .unwrap_or_else(unexpected)
}
