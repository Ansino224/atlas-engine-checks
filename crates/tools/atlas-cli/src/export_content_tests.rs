//! An export packs the imported products its scenes reach (EXP-C1) and the animations they play
//! (EXP-C2), names what cannot be shown, and `--strict` refuses it (EXP-B).

use atlas_assets::{decode_sound_product, EntryKind, PackReader};
use atlas_audio::{encode_wav16, Clip, LoadType};

use crate::export::{
    export_project_checked, export_project_with, export_value, Engine, ExportOptions,
};
use crate::export_tests::{files_under, Rig};
use crate::{parse_args, Command};

/// A project with two models (one of them also animated), a picture of a mesh, a graph, and a
/// model no scene of the export names.
fn rig() -> Rig {
    let rig = Rig::new();
    rig.scratch.write(
        "game/scenes/main.atl",
        "//! atlas scene 1\n{ entities: [\n\
         { id: \"ent_crate\", transform: { position: [1.0, 0.0, 0.0] }, Mesh: { path: \"models/crate.gltf\", texture: \"pictures/wood.png\", colour: [1.0, 1.0, 1.0, 1.0] } },\n\
         { id: \"ent_second\", transform: { position: [2.0, 0.0, 0.0] }, Mesh: { path: \"models/crate.gltf\", texture: \"\", colour: [1.0, 1.0, 1.0, 1.0] } },\n\
         { id: \"ent_hero1\", transform: { position: [3.0, 0.0, 0.0] }, Mesh: { path: \"models/hero.gltf\", texture: \"\", colour: [1.0, 1.0, 1.0, 1.0] }, Animator: { skeleton: \"models/hero.gltf\", clip: \"\", graph: \"anims/walk.atl\" } },\n\
         ] }\n",
    );
    for file in [
        "models/crate.gltf",
        "models/hero.gltf",
        "models/unused.gltf",
    ] {
        rig.scratch
            .write(&format!("game/{file}"), "{\"asset\":{\"version\":\"2.0\"}}");
    }
    let picture = rig.project().join("pictures/wood.png");
    std::fs::create_dir_all(picture.parent().unwrap()).unwrap();
    std::fs::write(&picture, atlas_image::encode_png(2, 2, &[7; 16]).unwrap()).unwrap();
    rig.scratch.write(
        "game/anims/walk.atl",
        "//! atlas anim_graph 1\n{ params: [], states: [ { name: \"walk\", clip: \"Walk\" } ], entry: \"walk\", transitions: [] }\n",
    );
    rig
}

fn strict() -> ExportOptions {
    ExportOptions {
        strict: true,
        ..ExportOptions::default()
    }
}

#[test]
fn export_names_each_animation_the_runner_cannot_play() {
    let rig = rig();
    let report = export_project_with(&rig.project(), &rig.preset("dist"), &rig.engine()).unwrap();
    let found: Vec<(&str, &str, &str, &str)> = report
        .not_shown
        .iter()
        .map(|f| {
            let reason = f.reason.split(':').next().unwrap();
            (f.path.as_str(), f.what, f.place.as_str(), reason)
        })
        .collect();
    assert_eq!(
        found,
        [
            (
                "anims/walk.atl",
                "animation graph",
                "scenes/main.atl entities[2].Animator.graph",
                "ATL-ANIM-0010"
            ),
            (
                "models/hero.gltf",
                "animation",
                "scenes/main.atl entities[2].Animator.skeleton",
                "ATL-ANIM-0007"
            ),
        ]
    );
    // Each is one coded line of the command and of the MCP result, and the export is written.
    let lines = report.lines();
    let value = format!("{:?}", export_value(&report));
    for file in &report.not_shown {
        let found: Vec<&String> = lines
            .iter()
            .filter(|l| {
                l.starts_with("atlas export: warning: ATL-EXPORT-0010")
                    && l.contains(&format!("`{}`", file.path))
                    && l.contains(&format!("{} `", file.what))
                    && l.contains(&file.place)
                    && l.contains(&file.reason)
            })
            .collect();
        assert_eq!(found.len(), 1, "{file:?}: {lines:?}");
        assert!(value.contains(&file.place), "{value}");
    }
    assert_eq!(
        lines
            .iter()
            .filter(|l| l.contains("ATL-EXPORT-0010"))
            .count(),
        2
    );
    assert_eq!(
        files_under(&rig.out("dist")),
        ["fall.atlaspack", "fall.exe"]
    );
}

/// The cooked entry scene and the place that asks for it: a product of every export.
const COOKED: (&str, &str) = ("scenes/main.atl.cooked", "project.atl entry_scene");

/// The path, the kind and the bytes of every entry of the pack of the export in `out`.
fn pack_of(rig: &Rig, out: &str) -> Vec<(String, EntryKind, Vec<u8>)> {
    let bytes = std::fs::read(rig.out(out).join("fall.atlaspack")).unwrap();
    let reader = PackReader::open("fall.atlaspack", &bytes).unwrap();
    reader
        .entries()
        .map(|e| {
            let data = reader.entry(&e.path).unwrap().to_vec();
            (e.path.clone(), e.kind, data)
        })
        .collect()
}

#[test]
fn a_product_nothing_reaches_is_not_packed() {
    let rig = rig();
    let report = export_project_with(&rig.project(), &rig.preset("dist"), &rig.engine()).unwrap();
    let entries = pack_of(&rig, "dist");
    let found: Vec<(&str, EntryKind)> = entries
        .iter()
        .map(|(path, kind, _)| (path.as_str(), *kind))
        .collect();
    assert_eq!(
        found,
        [
            ("anims/walk.atl", EntryKind::Document),
            ("manifest.atl", EntryKind::Document),
            ("models/crate.gltf.model", EntryKind::Model),
            ("models/hero.gltf.model", EntryKind::Model),
            ("pictures/wood.png.picture", EntryKind::Picture),
            ("project.atl", EntryKind::Document),
            ("scenes/main.atl", EntryKind::Scene),
            ("scenes/main.atl.cooked", EntryKind::CookedScene),
            ("settings.atl", EntryKind::Document),
        ]
    );
    assert_eq!(report.unused, ["models/unused.gltf"]);
    // Each product is in the report with the place that asks for it.
    let line = |path: &str, place: &str| {
        let lines = report.lines();
        assert!(
            lines
                .iter()
                .any(|l| l.contains(&format!("product {path} ")) && l.contains(place)),
            "{path}: {lines:?}"
        );
    };
    line(
        "models/crate.gltf.model",
        "scenes/main.atl entities[0].Mesh.path",
    );
    line(
        "pictures/wood.png.picture",
        "scenes/main.atl entities[0].Mesh.texture",
    );
    assert!(format!("{:?}", export_value(&report)).contains("entities[2].Mesh.path"));
}

/// The scenes a game goes to are in the pack, cooked: those a script names and those the settings
/// list for a name built while it runs. The game goes there, and says so when one is not there.
#[test]
fn the_scenes_a_game_can_go_to_are_packed() {
    let rig = Rig::new();
    let scene = |id: &str| {
        format!("//! atlas scene 1\n{{ entities: [ {{ id: \"{id}\", transform: {{}} }} ] }}\n")
    };
    for (file, id) in [
        ("main", "ent_first"),
        ("named", "ent_named"),
        ("level_1", "ent_listed"),
        ("draft", "ent_draft"),
    ] {
        rig.scratch
            .write(&format!("game/scenes/{file}.atl"), &scene(id));
    }
    rig.scratch.write(
        "game/scripts/goes.as",
        "int n = 0;\nvoid tick() {\n    n++;\n    if (n == 1) { change_scene(\"scenes/dr\" + \"aft.atl\"); }\n    if (n == 2) { change_scene(\"scenes/named.atl\"); }\n}\n",
    );
    let settings = std::fs::read_to_string(rig.project().join("settings.atl")).unwrap();
    let open = settings.find('{').unwrap() + 1;
    let (head, rest) = settings.split_at(open);
    let list = " pack: { include: [\"scenes/level_*.atl\"] },";
    rig.scratch
        .write("game/settings.atl", &format!("{head}{list}{rest}"));
    let report = export_project_with(&rig.project(), &rig.preset("dist"), &rig.engine()).unwrap();
    let entries = pack_of(&rig, "dist");
    let scenes: Vec<&str> = entries
        .iter()
        .map(|(path, ..)| path.as_str())
        .filter(|path| path.starts_with("scenes/"))
        .collect();
    assert_eq!(
        scenes,
        [
            "scenes/level_1.atl",
            "scenes/level_1.atl.cooked",
            "scenes/main.atl",
            "scenes/main.atl.cooked",
            "scenes/named.atl",
            "scenes/named.atl.cooked",
        ]
    );
    assert_eq!(report.unused, ["scenes/draft.atl"]);
    // The game of the pack: the draft is not there and it says so, the others are.
    let bytes = std::fs::read(rig.out("dist").join("fall.atlaspack")).unwrap();
    let source = std::sync::Arc::new(atlas_runtime::PackSource::open("fall", bytes).unwrap());
    let writes = atlas_runtime::Writes::User(rig.scratch.path().join("user"));
    let mut run = atlas_runtime::run_source(source, &writes, |_| {}).unwrap();
    run.step().unwrap();
    let said = run.diagnostic_lines().unwrap().join("\n");
    for word in ["ATL-PROJECT-0064", "scenes/draft.atl", "pack.include"] {
        assert!(said.contains(word), "{word} in {said}");
    }
    run.step().unwrap();
    run.step().unwrap();
    assert_eq!(run.scene(), "scenes/named.atl");
    run.change_scene("scenes/level_1.atl").unwrap();
    run.step().unwrap();
    assert_eq!(run.places().unwrap()[0].0, "ent_listed");
    // A scene that does not load stops the export, whoever goes there.
    rig.scratch.write(
        "game/scenes/level_1.atl",
        "//! atlas scene 1\n{ entities: 3 }\n",
    );
    let error =
        export_project_with(&rig.project(), &rig.preset("again"), &rig.engine()).unwrap_err();
    assert!(error.to_string().contains("scenes/level_1.atl"), "{error}");
}

#[test]
fn cook_with_products_is_byte_equal_at_1_and_4_threads() {
    // Two projects in two folders, one exported on each number of threads.
    let packs: Vec<Vec<u8>> = [1, 4, 4]
        .into_iter()
        .map(|threads| {
            let rig = rig();
            let engine = Engine {
                threads,
                ..rig.engine()
            };
            export_project_with(&rig.project(), &rig.preset("dist"), &engine).unwrap();
            let _ = pack_of(&rig, "dist");
            std::fs::read(rig.out("dist").join("fall.atlaspack")).unwrap()
        })
        .collect();
    assert!(packs[0] == packs[1], "1 and 4 threads");
    assert!(packs[1] == packs[2], "two folders");
}

#[test]
fn a_model_that_does_not_import_stops_the_export() {
    let rig = rig();
    rig.scratch.write("game/models/crate.gltf", "not a model");
    let error =
        export_project_with(&rig.project(), &rig.preset("dist"), &rig.engine()).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-EXPORT-0007", "{error}");
    assert!(error.to_string().contains("ATL-IMPORT-"), "{error}");
    assert!(!rig.out("dist").exists(), "nothing is written");
    // A picture where a model is asked for imports, and is no model.
    std::fs::remove_file(rig.project().join("models/crate.gltf")).unwrap();
    rig.scratch.write(
        "game/scenes/main.atl",
        "//! atlas scene 1\n{ entities: [ { id: \"ent_crate\", Mesh: { path: \"pictures/wood.png\", texture: \"\", colour: [1.0, 1.0, 1.0, 1.0] } } ] }\n",
    );
    let error =
        export_project_with(&rig.project(), &rig.preset("dist"), &rig.engine()).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-DRAW-0002", "{error}");
    assert!(!rig.out("dist").exists(), "nothing is written");
}

#[test]
fn an_export_the_runner_shows_whole_warns_of_nothing() {
    let rig = Rig::new();
    let report = export_project_checked(
        &rig.project(),
        &rig.preset("dist"),
        &rig.engine(),
        &strict(),
    )
    .unwrap();
    assert!(report.not_shown.is_empty());
    assert!(!report.lines().iter().any(|l| l.contains("ATL-EXPORT-0010")));
}

#[test]
fn strict_export_fails_on_them() {
    let rig = rig();
    let error = export_project_checked(
        &rig.project(),
        &rig.preset("dist"),
        &rig.engine(),
        &strict(),
    )
    .unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-EXPORT-0011", "{error}");
    let message = error.to_string();
    assert!(message.contains('2'), "{message}");
    assert!(message.contains("anims/walk.atl"), "{message}");
    assert!(!rig.out("dist").exists(), "nothing is written");
    assert_eq!(crate::export::exit_code(&error), 1, "the project's content");
}

/// MF-4 (MCP audit 2026-12-04): `project.export` over MCP takes `strict` as `--strict` does.
#[test]
fn project_export_over_mcp_takes_strict() {
    let rig = rig();
    let mut server = crate::export_tests::mcp_server(&rig);
    let refused = crate::export_tests::mcp_run(
        &mut server,
        "project.export",
        r#"{"out":"strict","strict":true}"#,
    );
    assert_eq!(
        refused.get("code"),
        Some(&atlas_mcp::Json::Str("ATL-EXPORT-0011".to_owned())),
        "{refused:?}"
    );
    assert!(!rig.project().join("strict").exists(), "nothing is written");
    for args in [r#"{"out":"loose"}"#, r#"{"out":"off","strict":false}"#] {
        let done = crate::export_tests::mcp_run(&mut server, "project.export", args);
        assert!(done.get("value").is_some(), "{args}: {done:?}");
    }
}

/// The scene of two models with the clips `Walk` and `Wave`, whose animators are `animators`.
fn animated(animators: &[&str]) -> Rig {
    let rig = Rig::new();
    let entities: Vec<String> = animators
        .iter()
        .enumerate()
        .map(|(i, fields)| format!("{{ id: \"ent_dancer{i}\", Animator: {{ {fields} }} }},\n"))
        .collect();
    let entities = entities.concat();
    rig.scratch.write(
        "game/scenes/main.atl",
        &format!("//! atlas scene 1\n{{ entities: [\n{entities}] }}\n"),
    );
    for file in ["models/rig.gltf", "models/twin.gltf"] {
        rig.scratch.write(
            &format!("game/{file}"),
            include_str!("../tests/fixtures/rig.gltf"),
        );
    }
    rig.scratch.write(
        "game/anims/both.atl",
        "//! atlas anim_graph 1\n{ parameters: [ { name: \"speed\", kind: \"float\" } ], states: [ { name: \"move\", blend: { by: \"speed\", points: [ { at: 0.0, clip: \"Wave\" }, { at: 1.0, clip: \"Walk\" } ] } } ], transitions: [] }\n",
    );
    rig
}

const WALKS: &str = "skeleton: \"models/rig.gltf\", clip: \"Walk\", graph: \"\"";
const GRAPH: &str = "skeleton: \"models/twin.gltf\", clip: \"\", graph: \"anims/both.atl\"";

/// The paths of the animation entries of a pack, and the reasons of the report for them.
fn animation_entries(rig: &Rig) -> Vec<(String, String)> {
    let report = export_project_checked(
        &rig.project(),
        &rig.preset("dist"),
        &rig.engine(),
        &strict(),
    )
    .unwrap();
    assert!(report.not_shown.is_empty(), "{:?}", report.not_shown);
    let entries = pack_of(rig, "dist");
    let animations: Vec<&str> = entries
        .iter()
        .filter(|(_, kind, _)| matches!(kind, EntryKind::Skeleton | EntryKind::Clip))
        .map(|(path, _, _)| path.as_str())
        .collect();
    let reasons: Vec<(String, String)> = report
        .products
        .iter()
        .filter(|(path, _)| !path.contains(".model") && path != COOKED.0)
        .cloned()
        .collect();
    let listed: Vec<&str> = reasons.iter().map(|(path, _)| path.as_str()).collect();
    assert_eq!(listed, animations);
    reasons
}

#[test]
fn an_unreached_clip_is_not_packed() {
    // `Wave` and the twin are in the project and nothing plays them.
    let rig = animated(&[WALKS, WALKS]);
    let row = |path: &str, reason: &str| (path.to_owned(), reason.to_owned());
    assert_eq!(
        animation_entries(&rig),
        [
            row(
                "models/rig.gltf.Walk.clip",
                "scenes/main.atl entities[0].Animator.clip"
            ),
            row(
                "models/rig.gltf.skeleton",
                "scenes/main.atl entities[0].Animator.skeleton"
            ),
        ]
    );
    assert!(pack_of(&rig, "dist")
        .iter()
        .all(
            |(path, _, _)| path.contains(".gltf.") == path.contains(".gltf")
                && !path.contains("Wave")
        ));
    // A graph reaches the clips its states name, of its animator's model.
    let rig = animated(&[WALKS, GRAPH]);
    let why = "anims/both.atl for scenes/main.atl entities[1].Animator.graph";
    assert_eq!(
        animation_entries(&rig),
        [
            row(
                "models/rig.gltf.Walk.clip",
                "scenes/main.atl entities[0].Animator.clip"
            ),
            row(
                "models/rig.gltf.skeleton",
                "scenes/main.atl entities[0].Animator.skeleton"
            ),
            row("models/twin.gltf.Walk.clip", why),
            row("models/twin.gltf.Wave.clip", why),
            row(
                "models/twin.gltf.skeleton",
                "scenes/main.atl entities[1].Animator.skeleton"
            ),
        ]
    );
}

/// An animator with a graph plays the graph: the clip it also names is not reached.
#[test]
fn the_clip_of_an_animator_with_a_graph_is_not_reached() {
    let rig = animated(&[
        "skeleton: \"models/rig.gltf\", clip: \"Nothing\", graph: \"anims/both.atl\"",
        "skeleton: \"\", clip: \"Walk\", graph: \"\"",
    ]);
    let found: Vec<String> = animation_entries(&rig).into_iter().map(|r| r.0).collect();
    assert_eq!(
        found,
        [
            "models/rig.gltf.Walk.clip",
            "models/rig.gltf.Wave.clip",
            "models/rig.gltf.skeleton"
        ]
    );
}

/// A model only code names (`pack.include` of the settings, or a script's literal) is packed as
/// its product with its skeleton and every clip, so code that sets an animator to it or to any of
/// its clips plays it from the pack (L-assets-18); it is not unused.
#[test]
fn a_model_only_code_names_packs_its_skeleton_and_every_clip() {
    for (file, text, why) in [
        (
            "settings.atl",
            "//! atlas settings 1\n{ pack: { include: [\"models/twin.gltf\"] } }\n",
            "settings.atl pack.include[0]",
        ),
        (
            "scripts/dance.lua",
            "access = {}\nlocal model = \"models/twin.gltf\"\nfunction tick(e) end\n",
            "scripts/dance.lua line 2",
        ),
    ] {
        let rig = animated(&[WALKS]);
        rig.scratch.write(&format!("game/{file}"), text);
        let row = |path: &str, reason: &str| (path.to_owned(), reason.to_owned());
        assert_eq!(
            animation_entries(&rig),
            [
                row(
                    "models/rig.gltf.Walk.clip",
                    "scenes/main.atl entities[0].Animator.clip"
                ),
                row(
                    "models/rig.gltf.skeleton",
                    "scenes/main.atl entities[0].Animator.skeleton"
                ),
                row("models/twin.gltf.Walk.clip", why),
                row("models/twin.gltf.Wave.clip", why),
                row("models/twin.gltf.skeleton", why),
            ],
            "{file}"
        );
        let entries = pack_of(&rig, "dist");
        let twin: Vec<(&str, EntryKind)> = entries
            .iter()
            .filter(|(path, ..)| path.starts_with("models/twin.gltf") && !path.contains(".gltf."))
            .chain(
                entries
                    .iter()
                    .filter(|(path, ..)| path == "models/twin.gltf.model"),
            )
            .map(|(path, kind, _)| (path.as_str(), *kind))
            .collect();
        assert_eq!(
            twin,
            [("models/twin.gltf.model", EntryKind::Model)],
            "{file}: the product, never the glTF"
        );
    }
}

#[test]
fn an_animation_that_cannot_play_is_named_and_not_packed() {
    let rig = animated(&[
        "skeleton: \"models/rig.gltf\", clip: \"Run\", graph: \"\"",
        "skeleton: \"models/twin.gltf\", clip: \"\", graph: \"\"",
        "skeleton: \"pictures/wood.png\", clip: \"Walk\", graph: \"\"",
    ]);
    let picture = rig.project().join("pictures/wood.png");
    std::fs::create_dir_all(picture.parent().unwrap()).unwrap();
    std::fs::write(&picture, atlas_image::encode_png(2, 2, &[7; 16]).unwrap()).unwrap();
    let report = export_project_with(&rig.project(), &rig.preset("dist"), &rig.engine()).unwrap();
    let found: Vec<(&str, &str, &str, &str)> = report
        .not_shown
        .iter()
        .map(|f| {
            let reason = f.reason.split(':').next().unwrap();
            (f.path.as_str(), f.what, f.place.as_str(), reason)
        })
        .collect();
    assert_eq!(
        found,
        [
            (
                "models/rig.gltf",
                "animation",
                "scenes/main.atl entities[0].Animator.clip",
                "ATL-ANIM-0008"
            ),
            (
                "models/twin.gltf",
                "animation",
                "scenes/main.atl entities[1].Animator.clip",
                "ATL-ANIM-0008"
            ),
            (
                "pictures/wood.png",
                "animation",
                "scenes/main.atl entities[2].Animator.skeleton",
                "ATL-ANIM-0007"
            ),
        ]
    );
    // Only the scene itself is made.
    let made = [(COOKED.0.to_owned(), COOKED.1.to_owned())];
    assert_eq!(report.products, made);
    // A graph whose clip the model does not have plays nothing.
    let rig = animated(&[GRAPH]);
    rig.scratch.write(
        "game/anims/both.atl",
        "//! atlas anim_graph 1\n{ parameters: [], states: [ { name: \"a\", clip: \"Walk\" }, { name: \"b\", clip: \"Run\" } ], transitions: [] }\n",
    );
    let report = export_project_with(&rig.project(), &rig.preset("dist"), &rig.engine()).unwrap();
    assert_eq!(report.not_shown.len(), 1, "{:?}", report.not_shown);
    assert!(report.not_shown[0].reason.starts_with("ATL-ANIM-0008"));
    assert_eq!(
        report.not_shown[0].place,
        "anims/both.atl for scenes/main.atl entities[0].Animator.graph"
    );
    assert_eq!(report.products, made);
}

#[test]
fn a_model_of_an_animation_that_does_not_import_stops_the_export() {
    let rig = animated(&[WALKS]);
    rig.scratch.write("game/models/rig.gltf", "not a model");
    let error =
        export_project_with(&rig.project(), &rig.preset("dist"), &rig.engine()).unwrap_err();
    assert!(error.to_string().contains("ATL-IMPORT-"), "{error}");
    assert!(!rig.out("dist").exists(), "nothing is written");
}

/// A clip that plays and has no entry (its name makes a path too long) is a refusal, not a clip
/// that is missing from the game.
#[test]
fn a_clip_whose_entry_has_no_path_stops_the_export() {
    let name = "w".repeat(1100);
    let rig = animated(&[&WALKS.replace("Walk", &name)]);
    rig.scratch.write(
        "game/models/rig.gltf",
        &include_str!("../tests/fixtures/rig.gltf").replace("\"Walk\"", &format!("\"{name}\"")),
    );
    let error =
        export_project_with(&rig.project(), &rig.preset("dist"), &rig.engine()).unwrap_err();
    assert!(error.to_string().contains("ATL-ASSET-0003"), "{error}");
    assert!(!rig.out("dist").exists(), "nothing is written");
}

#[test]
fn cook_with_animation_is_byte_equal_at_1_and_4_threads() {
    let packs: Vec<Vec<u8>> = [1, 4, 4]
        .into_iter()
        .map(|threads| {
            let rig = animated(&[WALKS, GRAPH]);
            let engine = Engine {
                threads,
                ..rig.engine()
            };
            export_project_with(&rig.project(), &rig.preset("dist"), &engine).unwrap();
            let entries = pack_of(&rig, "dist");
            let clips = entries.iter().filter(|e| e.1 == EntryKind::Clip).count();
            assert_eq!(clips, 3);
            std::fs::read(rig.out("dist").join("fall.atlaspack")).unwrap()
        })
        .collect();
    assert!(packs[0] == packs[1], "1 and 4 threads");
    assert!(packs[1] == packs[2], "two folders");
}

#[test]
fn the_checks_are_read_on_the_command_line() {
    let read = |items: &[&str]| {
        let args: Vec<String> = items.iter().map(|s| (*s).to_owned()).collect();
        match parse_args(&args).unwrap() {
            Command::Export { options, .. } => (options.strict, options.verify),
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(read(&["export"]), (false, false));
    assert_eq!(read(&["export", "--strict"]), (true, false));
    assert_eq!(read(&["export", "game", "--verify"]), (false, true));
    assert_eq!(
        read(&["export", "--verify", "--strict", "--notices"]),
        (true, true)
    );
}

/// A project whose settings declare a sound asset, with one of its files under settings of its own
/// and one sound nothing names.
fn sound_rig() -> Rig {
    let rig = rig();
    let asset = "//! atlas sound_asset 1\n{ clips: [{ sound: \"sounds/a.wav\" }, { sound: \"sounds/b.wav\" }] }\n";
    rig.scratch.write("game/sounds/steps.atl", asset);
    rig.scratch.write(
        "game/settings.atl",
        "//! atlas settings 1\n{ audio: { preload: [\"sounds/steps.atl\"] } }\n",
    );
    rig.scratch.write(
        "game/sounds/a.wav.atl",
        "//! atlas import 1\n{ sound: { trim: [0.0, 0.01], load: \"compressed\" } }\n",
    );
    for (file, frames) in [("a", 4_800), ("b", 2_400), ("unused", 10)] {
        let samples = (0..frames).map(|n| (n % 50) as f32 / 100.0).collect();
        let clip = Clip::new(48_000, 1, samples).unwrap();
        let path = rig.project().join(format!("sounds/{file}.wav"));
        std::fs::write(path, encode_wav16(&clip)).unwrap();
    }
    rig
}

#[test]
fn the_sounds_of_a_declared_asset_are_packed_cooked() {
    let rig = sound_rig();
    let report = export_project_with(&rig.project(), &rig.preset("dist"), &rig.engine()).unwrap();
    let entries = pack_of(&rig, "dist");
    let sounds: Vec<_> = entries
        .iter()
        .filter(|(path, ..)| path.starts_with("sounds/"))
        .collect();
    let names: Vec<(&str, EntryKind)> = sounds.iter().map(|e| (e.0.as_str(), e.1)).collect();
    assert_eq!(
        names,
        [
            ("sounds/a.wav.sound", EntryKind::CookedSound),
            ("sounds/b.wav.sound", EntryKind::CookedSound),
            ("sounds/steps.atl", EntryKind::Document),
        ]
    );
    let product = |n: usize| decode_sound_product("sound", &sounds[n].2).unwrap();
    assert_eq!(
        (product(0).frames, product(0).load),
        (480, LoadType::Compressed)
    );
    assert_eq!(
        (product(1).frames, product(1).load),
        (2_400, LoadType::Decoded)
    );
    // The settings document is read for the product, so it is not unused; the last sound is.
    assert_eq!(report.unused, ["models/unused.gltf", "sounds/unused.wav"]);
    let lines = report.lines();
    let has = |text: &str| lines.iter().any(|l| l.contains(text));
    assert!(has("pack cooked sound 2 files"), "{lines:?}");
    assert!(
        has("product sounds/a.wav.sound for sounds/steps.atl clips[0].sound"),
        "{lines:?}"
    );
    // The game needs the audio of the engine.
    let pack = std::fs::read(rig.out("dist").join("fall.atlaspack")).unwrap();
    let reader = PackReader::open("fall.atlaspack", &pack).unwrap();
    assert_eq!(reader.manifest().features, ["audio"]);
}

#[test]
fn cooked_sounds_are_byte_equal_at_1_and_4_threads() {
    let packs = [1, 4].map(|threads| {
        let rig = sound_rig();
        let engine = Engine {
            threads,
            ..rig.engine()
        };
        export_project_with(&rig.project(), &rig.preset("dist"), &engine).unwrap();
        std::fs::read(rig.out("dist").join("fall.atlaspack")).unwrap()
    });
    assert!(packs[0] == packs[1], "1 and 4 threads");
}

#[test]
fn a_sound_that_does_not_cook_stops_the_export_naming_it() {
    for (file, text, found) in [
        (
            "sounds/a.wav.atl",
            "//! atlas import 1\n{ sound: { trim: [0.0, 9.0] } }\n",
            ["ATL-AUDIO-0014", "sounds/a.wav"],
        ),
        (
            "sounds/a.wav.atl",
            "//! atlas import 1\n{ sound: { gain_db: 99.0 } }\n",
            ["ATL-IMPORT-0005", "sounds/a.wav.atl"],
        ),
        (
            "sounds/b.wav",
            "not a sound",
            ["ATL-AUDIO-", "sounds/b.wav"],
        ),
        (
            "sounds/steps.atl",
            "//! atlas sound_asset 1\n{ clips: [{ sound: \"sounds/a.wav\", weight: -1.0 }] }\n",
            ["ATL-AUDIO-0013", "sounds/steps.atl"],
        ),
        (
            "sounds/steps.atl",
            "//! atlas sound_asset 1\n{ clips: [{ sound: \"sounds/none.wav\" }] }\n",
            ["ATL-ASSET-0009", "sounds/none.wav"],
        ),
    ] {
        let rig = sound_rig();
        rig.scratch.write(&format!("game/{file}"), text);
        let error =
            export_project_with(&rig.project(), &rig.preset("dist"), &rig.engine()).unwrap_err();
        let message = error.to_string();
        for text in found {
            assert!(message.contains(text), "{file}: {message}");
        }
        assert!(!rig.out("dist").exists(), "nothing is written");
    }
}

/// A prefab with a part that draws and one that lights.
const LAMP: &str = "//! atlas prefab 1\n{ entities: [\n\
  { id: \"ent_stand\", transform: { position: [0.0, 0.0, 0.0] }, Look: { r: 0.5, g: 0.5, b: 0.5 } },\n\
  { id: \"ent_globe\", transform: { position: [0.0, 1.0, 0.0] }, Light: { kind: \"point\", intensity: 100.0, range: 5.0 } },\n\
  ] }\n";

/// The places of the run of `source` after a few ticks.
fn places_of(
    source: std::sync::Arc<dyn atlas_runtime::ContentSource>,
    user: &std::path::Path,
) -> Vec<(String, [f64; 3])> {
    let writes = atlas_runtime::Writes::User(user.to_owned());
    let mut run = atlas_runtime::run_source(source, &writes, |_| {}).unwrap();
    for _ in 0..3 {
        run.step().unwrap();
    }
    run.places().unwrap()
}

#[test]
fn the_export_of_a_scene_with_prefabs_carries_them_and_runs_alike() {
    let rig = Rig::new();
    rig.scratch.write(
        "game/scenes/main.atl",
        "//! atlas scene 1\n{ entities: [ { id: \"ent_alone\" } ], instances: [\n\
         { id: \"ins_lamp1\", prefab: \"lamp\" },\n\
         { id: \"ins_lamp2\", prefab: \"lamp\", overrides: [ { target: \"ent_stand\", op: \"set\", path: \"transform\", value: { position: [4.0, 0.0, 0.0] } } ] },\n\
         ] }\n",
    );
    rig.scratch.write("game/prefabs/lamp.atl", LAMP);
    rig.scratch.write("game/prefabs/unused.atl", LAMP);
    let report = export_project_with(&rig.project(), &rig.preset("dist"), &rig.engine()).unwrap();
    let entries = pack_of(&rig, "dist");
    let paths: Vec<&str> = entries.iter().map(|(path, _, _)| path.as_str()).collect();
    assert!(paths.contains(&"prefabs/lamp.atl"), "{paths:?}");
    assert!(!paths.contains(&"prefabs/unused.atl"), "{paths:?}");
    assert_eq!(report.unused, ["prefabs/unused.atl"]);

    // The exported game runs the instances where the project folder does.
    let bytes = std::fs::read(rig.out("dist").join("fall.atlaspack")).unwrap();
    let pack = atlas_runtime::PackSource::open("fall.atlaspack", bytes).unwrap();
    let user = rig.scratch.path().join("user");
    let from_pack = places_of(std::sync::Arc::new(pack), &user);
    let folder = atlas_runtime::FolderSource::new(&rig.project());
    let from_folder = places_of(std::sync::Arc::new(folder), &user);
    assert_eq!(from_pack.len(), 5, "{from_pack:?}");
    assert_eq!(from_pack, from_folder);
}

#[test]
fn the_clips_of_a_prefabs_animator_are_packed() {
    let rig = animated(&[]);
    rig.scratch.write(
        "game/scenes/main.atl",
        "//! atlas scene 1\n{ instances: [ { id: \"ins_dancer\", prefab: \"dancer\" } ] }\n",
    );
    rig.scratch.write(
        "game/prefabs/dancer.atl",
        &format!("//! atlas prefab 1\n{{ entities: [ {{ id: \"ent_dancer\", Animator: {{ {WALKS} }} }} ] }}\n"),
    );
    let row = |path: &str, reason: &str| (path.to_owned(), reason.to_owned());
    assert_eq!(
        animation_entries(&rig),
        [
            row(
                "models/rig.gltf.Walk.clip",
                "prefabs/dancer.atl entities[0].Animator.clip"
            ),
            row(
                "models/rig.gltf.skeleton",
                "prefabs/dancer.atl entities[0].Animator.skeleton"
            ),
        ]
    );
}
