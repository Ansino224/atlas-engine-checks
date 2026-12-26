//! Sample programs, group group: domain PROJECT, the group, ungroup, pivot and keep-world
//! reparent commands of GR-2 and the sibling order and sections of HO-2. The table is in `samples.rs`.

// Clippy accepts a wildcard of `super` when the crate is built for tests, so the expectation holds only otherwise.
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the programs share the imports and helpers of the table file"
    )
)]
use super::*;

use super::programs_b::SceneRig;

fn floats(values: &[f64]) -> Value {
    Value::List(values.iter().map(|v| Value::Float(*v)).collect())
}

fn object(fields: Vec<(&str, Value)>) -> Value {
    Value::Struct(
        fields
            .into_iter()
            .map(|(name, value)| (name.to_owned(), value))
            .collect(),
    )
}

/// Runs a scene command whose arguments are lists or structs, as agent `ana`.
fn run(
    rig: &mut SceneRig,
    id: &str,
    args: Vec<(&str, Value)>,
) -> atlas_core::Result<command::RunResult> {
    let actor = command::Actor::agent("ana")?;
    let request = command::Request::new(id, object(args));
    rig.commands.run(&mut rig.host, &actor, &request)
}

/// A scene with two roots and a child of the first: `ent_rootx` > `ent_leafx`, `ent_otherx`.
fn three(tag: &str) -> Option<SceneRig> {
    let mut rig = SceneRig::new(tag, true)?;
    for (name, id, parent) in [
        ("Root", "ent_rootx", None),
        ("Leaf", "ent_leafx", Some("ent_rootx")),
        ("Other", "ent_otherx", None),
    ] {
        let mut args = vec![
            ("name", Value::Str(name.into())),
            ("id", Value::Str(id.into())),
        ];
        if let Some(parent) = parent {
            args.push(("parent", Value::Str(parent.into())));
        }
        run(&mut rig, "scene.entity.create", args).ok()?;
    }
    Some(rig)
}

fn ids(list: &[&str]) -> Value {
    Value::List(list.iter().map(|id| Value::Str((*id).into())).collect())
}

/// Grouping a child of one entity with a root.
pub(super) fn project_0038() -> AtlasError {
    let Some(mut rig) = three("0038") else {
        return unexpected();
    };
    run(
        &mut rig,
        "scene.group.create",
        vec![("ids", ids(&["ent_leafx", "ent_otherx"]))],
    )
    .err()
    .unwrap_or_else(unexpected)
}

/// Ungrouping an entity that is neither a Group nor a Folder.
pub(super) fn project_0039() -> AtlasError {
    let Some(mut rig) = three("0039") else {
        return unexpected();
    };
    run(
        &mut rig,
        "scene.group.ungroup",
        vec![("id", Value::Str("ent_rootx".into()))],
    )
    .err()
    .unwrap_or_else(unexpected)
}

/// Setting the pivot of an entity that is not a Group.
pub(super) fn project_0040() -> AtlasError {
    let Some(mut rig) = three("0040") else {
        return unexpected();
    };
    run(
        &mut rig,
        "scene.group.pivot",
        vec![
            ("id", Value::Str("ent_rootx".into())),
            (
                "transform",
                object(vec![("position", floats(&[0.0, 1.0, 0.0]))]),
            ),
        ],
    )
    .err()
    .unwrap_or_else(unexpected)
}

/// Moving a turned box under a parent stretched along one axis, keeping its world place.
pub(super) fn project_0041() -> AtlasError {
    let Some(mut rig) = SceneRig::new("0041", true) else {
        return unexpected();
    };
    let made = [
        (
            "Wide",
            "ent_widex",
            object(vec![("scale", floats(&[3.0, 1.0, 1.0]))]),
        ),
        (
            "Turned",
            "ent_turned",
            object(vec![(
                "rotation",
                floats(&[0.0, 0.382_683_432_365_089_8, 0.0, 0.923_879_532_511_286_7]),
            )]),
        ),
    ]
    .into_iter()
    .try_for_each(|(name, id, transform)| {
        run(
            &mut rig,
            "scene.entity.create",
            vec![
                ("name", Value::Str(name.into())),
                ("id", Value::Str(id.into())),
                ("fields", object(vec![("transform", transform)])),
            ],
        )
        .map(|_| ())
    });
    if made.is_err() {
        return unexpected();
    }
    run(
        &mut rig,
        "scene.entity.reparent",
        vec![
            ("id", Value::Str("ent_turned".into())),
            ("parent", Value::Str("ent_widex".into())),
        ],
    )
    .err()
    .unwrap_or_else(unexpected)
}

/// Naming as the primary part of a group an entity that is not under it.
pub(super) fn project_0042() -> AtlasError {
    let Some(mut rig) = three("0042") else {
        return unexpected();
    };
    let group = run(
        &mut rig,
        "scene.group.create",
        vec![("ids", ids(&[])), ("id", Value::Str("ent_crate".into()))],
    );
    if group.is_err() {
        return unexpected();
    }
    run(
        &mut rig,
        "scene.entity.set",
        vec![
            ("id", Value::Str("ent_crate".into())),
            ("path", Value::Str("Group.primary".into())),
            ("value", Value::Str("ent_rootx".into())),
        ],
    )
    .err()
    .unwrap_or_else(unexpected)
}

/// Giving a Folder a position.
pub(super) fn project_0043() -> AtlasError {
    let Some(mut rig) = SceneRig::new("0043", true) else {
        return unexpected();
    };
    let folder = run(
        &mut rig,
        "scene.group.create",
        vec![
            ("ids", ids(&[])),
            ("kind", Value::Str("folder".into())),
            ("id", Value::Str("ent_shelf".into())),
        ],
    );
    if folder.is_err() {
        return unexpected();
    }
    run(
        &mut rig,
        "scene.entity.set",
        vec![
            ("id", Value::Str("ent_shelf".into())),
            ("path", Value::Str("transform".into())),
            (
                "value",
                object(vec![("position", floats(&[1.0, 0.0, 0.0]))]),
            ),
        ],
    )
    .err()
    .unwrap_or_else(unexpected)
}

/// Moving an entity to an index past the end of its new siblings.
pub(super) fn project_0044() -> AtlasError {
    let Some(mut rig) = three("0044") else {
        return unexpected();
    };
    run(
        &mut rig,
        "scene.entity.reparent",
        vec![
            ("id", Value::Str("ent_otherx".into())),
            ("parent", Value::Str("ent_rootx".into())),
            ("index", Value::Int(5)),
        ],
    )
    .err()
    .unwrap_or_else(unexpected)
}

/// Two root folders that both place the lights.
pub(super) fn project_0045() -> AtlasError {
    let Some(mut rig) = SceneRig::new("0045", true) else {
        return unexpected();
    };
    for id in ["ent_lightsa", "ent_lightsb"] {
        let folder = run(
            &mut rig,
            "scene.entity.create",
            vec![
                ("name", Value::Str("Lights".into())),
                ("id", Value::Str(id.into())),
                (
                    "fields",
                    object(vec![("Folder", object(vec![("place", ids(&["light"]))]))]),
                ),
            ],
        );
        if folder.is_err() {
            return unexpected();
        }
    }
    let scene = rig
        .host
        .session
        .as_ref()
        .and_then(|session| session.scene("scenes/main.atl"));
    scene
        .and_then(|doc| atlas_project::section_problems(doc).into_iter().next())
        .unwrap_or_else(unexpected)
}

/// A key of the Studio asked of the project's settings.
pub(super) fn project_0046() -> AtlasError {
    let Some(mut rig) = SceneRig::new("0046", false) else {
        return unexpected();
    };
    rig.call(
        "ana",
        "settings.set",
        &[("key", "studio.snap.move"), ("value", "1")],
    )
    .err()
    .unwrap_or_else(unexpected)
}

/// A retired setting (RN-2) set again through the settings commands.
pub(super) fn project_0047() -> AtlasError {
    let Some(mut rig) = SceneRig::new("0047", false) else {
        return unexpected();
    };
    rig.call(
        "ana",
        "settings.set",
        &[("key", "boot.max_ticks"), ("value", "120")],
    )
    .err()
    .unwrap_or_else(unexpected)
}

/// A project that asks for no ticks at all.
pub(super) fn project_0048() -> AtlasError {
    let settings = "//! atlas settings 1\n{ boot: { rate_hz: 0 } }\n";
    atlas_project::run_values_of("settings.atl", settings)
        .err()
        .unwrap_or_else(unexpected)
}

/// A project that tries to turn its log off.
pub(super) fn project_0049() -> AtlasError {
    let settings = "//! atlas settings 1\n{ log: { level: \"off\" } }\n";
    atlas_project::log_settings_of("settings.atl", settings)
        .err()
        .unwrap_or_else(unexpected)
}

/// A project whose range of aspects ends before it begins.
pub(super) fn project_0051() -> AtlasError {
    let settings = "//! atlas settings 1\n{ display: { aspect_min: 2.0, aspect_max: 1.5 } }\n";
    atlas_project::view_settings_of("settings.atl", settings)
        .err()
        .unwrap_or_else(unexpected)
}

/// A project whose save kind does not say what a load does with the rest of the game.
pub(super) fn project_0054() -> AtlasError {
    let kinds = "//! atlas save_kinds 1\n{ kinds: [ { name: \"checkpoint\" } ] }\n";
    atlas_project::save_kinds_of("saves.atl", kinds)
        .err()
        .unwrap_or_else(unexpected)
}

/// A project that mutes a code of an extension that is not loaded.
pub(super) fn project_0050() -> AtlasError {
    let settings = "//! atlas settings 1\n{ log: { mute: [\"ATL-EXTRA-0001\"] } }\n";
    let known = |code: atlas_core::ErrorCode| code.domain() != "EXTRA";
    atlas_project::log_settings_of("settings.atl", settings)
        .map(|log| log.unknown_mutes("settings.atl", &known))
        .ok()
        .and_then(|warnings| warnings.into_iter().next())
        .unwrap_or_else(unexpected)
}

/// A project that lets the person playing keep the size of the 3D picture, which is not theirs.
pub(super) fn project_0053() -> AtlasError {
    let settings =
        "//! atlas settings 1\n{ player_settings: { enabled: true, keep: [\"render.scale\"] } }\n";
    atlas_project::kept_player_settings_of("settings.atl", Some(settings))
        .err()
        .unwrap_or_else(unexpected)
}
