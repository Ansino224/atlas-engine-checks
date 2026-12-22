//! Old files keep loading (docs/design/foundations/format-upgrades.md). Each test reads every
//! fixture of one format under `tests/fixtures/formats/<format>/v<N>/` and checks a few values.

#![allow(
    clippy::unwrap_used,
    reason = "a test unwraps what its own fixtures must give"
)]

use std::path::{Path, PathBuf};

use atlas_command::{Grants, Tier};
use atlas_core::AtlasError;
use atlas_project::{
    export_presets_of, export_presets_text, format_limits_of, input_map, input_map_of, mcp_grants,
    mcp_grants_of, mcp_grants_text, physics_settings_of, profile_budgets_of, save_kinds_of,
    script_files_of, BuildProfile, ExportTarget, GameIdentity, GameVersion, Manifest, McpGrants, PhysicsEngine,
    ProjectPhysics, Session, EXPORT_FILE, EXPORT_VERSION, INPUT_VERSION, MCP_GRANTS_FILE,
    MCP_GRANTS_VERSION, SAVE_KINDS_VERSION, SCENE_VERSION, SETTINGS_VERSION, Start,
};

/// The refusal of a document newer than this build reads.
const NEWER: &str = "ATL-FORMAT-0007";

/// `text` (a document whose first line is its header) with the header version `version + 1`.
fn newer(text: &str, version: u32) -> String {
    let (header, rest) = text.split_once('\n').unwrap();
    let doc_type = header.split_whitespace().nth(2).unwrap();
    format!("//! atlas {doc_type} {}\n{rest}", version + 1)
}

fn code<T>(result: atlas_core::Result<T>) -> String {
    result
        .err()
        .map(|e: AtlasError| e.code().to_string())
        .unwrap_or_default()
}

fn fixture(format: &str, version: u32, file: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/formats")
        .join(format)
        .join(format!("v{version}"))
        .join(file);
    std::fs::read_to_string(&path).unwrap()
}

/// A project folder of its own, removed at the end of the test.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("atlas-old-formats-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        Self(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn old_project_fixtures_load() {
    let manifest = Manifest::parse("project.atl", &fixture("project", 1, "project.atl")).unwrap();
    assert_eq!(manifest.name, "menued");
    assert_eq!(manifest.entry_scene, "scenes/main.atl");
    assert_eq!(manifest.settings, "settings.atl");
}

#[test]
fn old_scene_fixtures_load() {
    let folder = Folder::new("scene");
    let root = &folder.0;
    std::fs::write(
        root.join("project.atl"),
        fixture("project", 1, "project.atl"),
    )
    .unwrap();
    std::fs::write(root.join("settings.atl"), "//! atlas settings 1\n{}\n").unwrap();
    std::fs::write(
        root.join("scenes/main.atl"),
        fixture("scene", 1, "main.atl"),
    )
    .unwrap();
    let mut session = Session::open(root).unwrap();
    let scene = session.open_scene("scenes/main.atl").unwrap();
    assert_eq!(scene.entities().len(), 3);
    assert!(scene.entity("ent_player1").is_some());
    assert!(scene.entity("ent_hudscreen").is_some());
}

#[test]
fn scene_newer_version_is_refused() {
    assert_eq!(SCENE_VERSION, atlas_scene::PREFAB_VERSION);
    let folder = Folder::new("scene-newer");
    let root = &folder.0;
    std::fs::write(
        root.join("project.atl"),
        fixture("project", 1, "project.atl"),
    )
    .unwrap();
    std::fs::write(root.join("settings.atl"), "//! atlas settings 1\n{}\n").unwrap();
    std::fs::write(
        root.join("scenes/main.atl"),
        newer(&fixture("scene", 1, "main.atl"), SCENE_VERSION),
    )
    .unwrap();
    let mut session = Session::open(root).unwrap();
    assert_eq!(
        code(session.open_scene("scenes/main.atl").map(|_| ())),
        NEWER
    );
}

#[test]
fn input_newer_version_is_refused() {
    let text = newer(&fixture("input", 1, "input.atl"), INPUT_VERSION);
    assert_eq!(code(input_map_of("input.atl", &text)), NEWER);
}

#[test]
fn project_settings_newer_version_is_refused() {
    for file in ["new.atl", "full.atl"] {
        let text = newer(&fixture("project_settings", 1, file), SETTINGS_VERSION);
        assert_eq!(code(format_limits_of(file, &text)), NEWER, "{file}");
        assert_eq!(code(profile_budgets_of(file, &text)), NEWER, "{file}");
        assert_eq!(code(physics_settings_of(file, &text)), NEWER, "{file}");
        assert_eq!(code(script_files_of(file, &text)), NEWER, "{file}");
    }
    // The settings also name the input map: that reader refuses a newer file too.
    let folder = Folder::new("settings-newer");
    let root = &folder.0;
    let manifest = Manifest::parse("project.atl", &fixture("project", 1, "project.atl")).unwrap();
    let settings = newer("//! atlas settings 1\n{}\n", SETTINGS_VERSION);
    std::fs::write(root.join("settings.atl"), settings).unwrap();
    assert_eq!(code(input_map(root, &manifest)), NEWER);
}

#[test]
fn old_save_kinds_fixtures_load() {
    let text = fixture("save_kinds", 1, "saves.atl");
    let read = save_kinds_of("saves.atl", &text).unwrap();
    assert_eq!(read.values.len(), 2);
    assert_eq!(read.values[1].start, Start::Flag(false));
    assert_eq!(read.kinds[0].name, "checkpoint");
    assert_eq!(read.kinds[0].entities[0].keep[1], "Health.now");
    assert!(read.kinds[0].keeps_value("bag.red_key"));
    let newer = newer(&text, SAVE_KINDS_VERSION);
    assert_eq!(code(save_kinds_of("saves.atl", &newer)), NEWER);
}

#[test]
fn old_input_fixtures_load() {
    let map = input_map_of("input.atl", &fixture("input", 1, "input.atl")).unwrap();
    assert_eq!(map.contexts.len(), 1);
    assert_eq!(map.contexts[0].name, "gameplay");
    assert!(map.contexts[0].active);
    assert_eq!(map.vectors.len(), 1);
    assert_eq!(map.vectors[0].name, "move");
}

#[test]
fn old_project_settings_fixtures_load() {
    // What a new project writes: every setting at its default.
    let new = fixture("project_settings", 1, "new.atl");
    assert_eq!(
        format_limits_of("new.atl", &new).unwrap().max_items,
        atlas_format::Limits::project().max_items
    );
    assert!(profile_budgets_of("new.atl", &new).unwrap().is_empty());
    assert_eq!(
        physics_settings_of("new.atl", &new).unwrap(),
        ProjectPhysics::default()
    );

    // Every section set.
    let full = fixture("project_settings", 1, "full.atl");
    assert_eq!(
        format_limits_of("full.atl", &full).unwrap().max_items,
        2_000_000
    );
    assert_eq!(
        profile_budgets_of("full.atl", &full).unwrap(),
        [("ui.layout".to_string(), 2.0), ("physics".to_string(), 1.5)]
    );
    assert_eq!(
        physics_settings_of("full.atl", &full).unwrap(),
        ProjectPhysics {
            backend: PhysicsEngine::Rapier,
            gravity: [0.0, -1.62, 0.0],
            ..ProjectPhysics::default()
        }
    );
}

#[test]
fn grants_file_round_trips_and_old_fixtures_load() {
    let text = fixture("mcp_grants", 1, "grants.atl");
    let grants = mcp_grants_of(MCP_GRANTS_FILE, &text).unwrap();
    let edit = Grants::read_only().with(Tier::Edit);
    assert_eq!(grants.default, edit);
    assert_eq!(grants.for_actor("mcp-claude-code"), edit.with(Tier::Run));
    assert_eq!(grants.for_actor("mcp-reviewer"), Grants::read_only());
    assert_eq!(grants.for_actor("mcp-someone"), edit);

    // Written and read again: the same grants.
    let again = mcp_grants_of(MCP_GRANTS_FILE, &mcp_grants_text(&grants).unwrap()).unwrap();
    assert_eq!(again, grants);
    let empty = McpGrants::default();
    assert_eq!(empty.for_actor("anyone"), Grants::all());
    let empty_text = mcp_grants_text(&empty).unwrap();
    assert_eq!(mcp_grants_of(MCP_GRANTS_FILE, &empty_text).unwrap(), empty);

    // Newer files, other document types and bad entries are refused with the key.
    assert_eq!(
        code(mcp_grants_of("g.atl", &newer(&text, MCP_GRANTS_VERSION))),
        NEWER
    );
    let other = text.replace("mcp_grants", "settings");
    assert_eq!(code(mcp_grants_of("g.atl", &other)), "ATL-PROJECT-0029");
    for (bad, key) in [
        ("{ default: [\"root\"] }", "default[0]"),
        ("{ default: \"read\" }", "default"),
        ("{ actors: [ { tiers: [\"read\"] } ] }", "actors[0].id"),
        (
            "{ actors: [ { id: \"a\", tiers: [\"read\"] }, { id: \"a\", tiers: [] } ] }",
            "actors[1].id",
        ),
        ("{ actors: [ { id: \"a\" } ] }", "actors[0].tiers"),
        ("{ extra: 1 }", "extra"),
    ] {
        let doc = format!("//! atlas mcp_grants 1\n{bad}\n");
        let error = mcp_grants_of("g.atl", &doc).err().unwrap();
        assert_eq!(error.code().to_string(), "ATL-PROJECT-0029", "{bad}");
        assert!(
            error.to_string().contains(&format!("`{key}`")),
            "{bad}: {error}"
        );
    }

    // A project without the file has none; with it, the file is read.
    let folder = Folder::new("grants");
    assert_eq!(mcp_grants(&folder.0).unwrap(), None);
    std::fs::create_dir_all(folder.0.join(".atlas")).unwrap();
    std::fs::write(folder.0.join(MCP_GRANTS_FILE), &text).unwrap();
    assert_eq!(mcp_grants(&folder.0).unwrap(), Some(grants));

    // A grants path that cannot be read (a folder) is an I/O error, not "no file".
    let broken = Folder::new("grants-dir");
    std::fs::create_dir_all(broken.0.join(MCP_GRANTS_FILE)).unwrap();
    assert_eq!(code(mcp_grants(&broken.0)), "ATL-PROJECT-0005");
}

#[test]
fn old_export_fixtures_load() {
    let text = fixture("export", 1, "export.atl");
    let presets = export_presets_of(EXPORT_FILE, &text).unwrap();
    assert_eq!(presets.len(), 2);
    let ship = &presets[0];
    assert_eq!(ship.name, "Windows x64");
    assert_eq!(ship.target, ExportTarget::WindowsX64);
    assert_eq!(ship.profile, BuildProfile::Release);
    assert_eq!(ship.out.as_deref(), Some("dist/windows"));
    assert_eq!(ship.include, vec!["extra/**".to_owned()]);
    assert_eq!(ship.exclude, vec!["extra/drafts/*".to_owned()]);
    assert!(!ship.symbols);
    // A file written before the field (2026-12-02) has no notices.
    assert!(presets.iter().all(|p| !p.notices));
    assert_eq!(presets[1].profile, BuildProfile::Debug);
    assert!(presets[1].symbols);
    assert_eq!(presets[1].out, None);
    assert_eq!(
        code(export_presets_of(
            EXPORT_FILE,
            &newer(&text, EXPORT_VERSION)
        )),
        NEWER
    );
    // The upgrade: the writer makes version 2 of it, with the same presets.
    let upgraded = export_presets_text(&presets).unwrap();
    assert!(upgraded.starts_with("//! atlas export 2\n"), "{upgraded}");
    assert_eq!(export_presets_of(EXPORT_FILE, &upgraded).unwrap(), presets);
    // Version 2 adds the identity (2026-12-03, EXP-D).
    let text = fixture("export", 2, "export.atl");
    let presets = export_presets_of(EXPORT_FILE, &text).unwrap();
    let identity = &presets[0].identity;
    assert_eq!(identity.icon.as_deref(), Some("art/icon.png"));
    assert_eq!(identity.company.as_deref(), Some("Acme"));
    assert_eq!(identity.copyright.as_deref(), Some("Copyright 2026 Acme"));
    assert_eq!(identity.product.as_deref(), Some("Fall Game"));
    assert_eq!(identity.version, GameVersion::parse("1.2.0"));
    assert!(presets[0].notices);
    assert_eq!(presets[1].identity, GameIdentity::default());
    assert_eq!(
        code(export_presets_of(
            EXPORT_FILE,
            &newer(&text, EXPORT_VERSION)
        )),
        NEWER
    );
}

#[test]
fn export_settings_v1_loads() {
    let presets = export_presets_of(EXPORT_FILE, &fixture("export", 1, "export.atl")).unwrap();
    assert!(presets
        .iter()
        .all(|p| p.identity == GameIdentity::default()));
}
