//! The commands over the selected entities (duplicate, delete, rename, cut, copy, the parent
//! list) from every way in: a key, the palette, the Edit menu. With nothing selected they are
//! disabled and run nothing; with a selection they act on it. None ever reaches the project
//! without its arguments (owner report 2026-12-11: `ATL-CMD-0004 Bad arguments for
//! scene.entity.duplicate: the field id is missing`).

use atlas_platform::Key as PKey;
use atlas_reflect::Value;
use atlas_ui::commands::{Availability, CommandCatalog};

use crate::commands::needs_selection;
use crate::panels::console;
use crate::studio_support::Rig;

const CTRL: PKey = PKey::Control;

/// The code of a command called with arguments that do not match its schema.
const BAD_ARGUMENTS: &str = "ATL-CMD-0004"; // fixed: atlas-command BAD_ARGUMENTS

fn bad_arguments(r: &Rig) -> Vec<String> {
    r.studio()
        .shared()
        .diagnostics
        .iter()
        .filter(|d| d.code == BAD_ARGUMENTS)
        .map(|d| d.message.clone())
        .collect()
}

fn search(r: &mut Rig, query: &str) -> Vec<String> {
    r.key(PKey::Char('K'), &[CTRL]);
    r.type_text(query);
    r.settle();
    let found = r.studio().palette_results().to_vec();
    r.key(PKey::Escape, &[]);
    found
}

/// One console line, the console focused by a click on it, its line selected.
fn focus_console_line(r: &mut Rig) {
    let line = atlas_core::err!(
        atlas_project::errors::UNKNOWN_COMPONENT,
        component = "Wheel",
        known = "none"
    );
    r.s.app_mut()
        .shared_mut()
        .report(crate::panel::Diagnostic::of(&line, None));
    r.settle();
    let c = r.panel(console::ID).expect("console");
    let first = r.under(c, &[console::LIST, "d0"]).expect("a console line");
    r.click_node(first, &[]);
    assert_eq!(r.studio().panels_focused_for_tests(), Some(console::ID));
}

/// The owner's report, exactly: nothing selected, a console line clicked, `Ctrl+D`.
#[test]
fn ctrl_d_in_the_console_with_no_entity_selected_does_nothing_and_reports_nothing() {
    let mut r = Rig::new("selcmd-console-none");
    focus_console_line(&mut r);
    assert!(r.selected().is_empty());
    let before = r.scene_text();
    r.key(PKey::Char('D'), &[CTRL]);
    r.settle();
    assert_eq!(bad_arguments(&r), Vec::<String>::new());
    assert_eq!(r.scene_text(), before);
}

/// The keys of the entities act where entities are shown: in the console, with an entity
/// selected, `Ctrl+D`, `Delete` and `F2` leave the scene alone.
#[test]
fn entity_keys_in_the_console_leave_the_selected_entity_alone() {
    let mut r = Rig::new("selcmd-console-some");
    r.click_row("ent_gamma", &[]);
    focus_console_line(&mut r);
    assert_eq!(r.selected(), ["ent_gamma"]);
    let before = r.scene_text();
    for (k, held) in [
        (PKey::Char('D'), &[CTRL][..]),
        (PKey::Char('G'), &[CTRL][..]),
        (PKey::Char('G'), &[CTRL, PKey::Alt][..]),
        (PKey::Char('G'), &[CTRL, PKey::Shift][..]),
        (PKey::Char('U'), &[CTRL][..]),
        (PKey::Delete, &[][..]),
        (PKey::F(2), &[][..]),
    ] {
        r.key(k, held);
        r.settle();
        assert_eq!(r.scene_text(), before, "{k:?}");
        assert_eq!(r.selected(), ["ent_gamma"], "{k:?}");
        assert_eq!(r.studio().panels_focused_for_tests(), Some(console::ID));
    }
    assert_eq!(bad_arguments(&r), Vec::<String>::new());
}

/// A selection that names no entity of the scene is no selection.
#[test]
fn a_selection_of_an_entity_that_is_gone_disables_duplicate() {
    let mut r = Rig::new("selcmd-stale");
    r.s.app_mut().shared_mut().selection.set("ent_gone1");
    r.settle();
    let ctx = r.studio().context_for_tests().clone();
    let catalog = r.studio().catalog_for_tests();
    assert_eq!(
        catalog.availability("scene.entity.duplicate", &ctx),
        Availability::Disabled
    );
    r.key(PKey::Char('D'), &[CTRL]);
    r.settle();
    assert_eq!(bad_arguments(&r), Vec::<String>::new());
}

#[test]
fn duplicate_delete_and_rename_keys_with_nothing_selected_do_nothing_and_report_nothing() {
    let mut r = Rig::new("selcmd-keys-none");
    assert!(r.selected().is_empty());
    let before = r.scene_text();
    r.key(PKey::Char('D'), &[CTRL]);
    r.key(PKey::Delete, &[]);
    r.key(PKey::F(2), &[]);
    r.settle();
    assert_eq!(bad_arguments(&r), Vec::<String>::new());
    assert_eq!(r.scene_text(), before);
}

#[test]
fn with_nothing_selected_the_selection_commands_are_disabled_and_the_palette_hides_them() {
    let mut r = Rig::new("selcmd-palette-none");
    let catalog = r.studio().catalog_for_tests();
    let ctx = r.studio().context_for_tests().clone();
    for id in [
        "scene.entity.duplicate",
        "scene.entity.delete",
        "scene.entity.rename",
        "scene.entity.copy",
        "hierarchy.cut",
        "hierarchy.reparent",
        "studio.scene.group",
        "studio.scene.group_folder",
        "studio.scene.ungroup",
        "studio.scene.select_children",
    ] {
        assert!(needs_selection(id), "{id}");
        assert_eq!(
            catalog.availability(id, &ctx),
            Availability::Disabled,
            "{id}"
        );
    }
    for query in ["duplicate", "delete", "rename"] {
        let ids = search(&mut r, query);
        assert!(
            !ids.iter().any(|id| needs_selection(id)),
            "{query}: {ids:?}"
        );
    }
    assert_eq!(bad_arguments(&r), Vec::<String>::new());
}

#[test]
fn duplicate_by_key_and_palette_duplicates_every_selected_entity_in_one_undo_step() {
    let mut r = Rig::new("selcmd-several");
    let count = r.entity_count();
    r.click_row("ent_gamma", &[]);
    r.click_row("ent_bravo", &[CTRL]);
    assert_eq!(r.selected().len(), 2);
    r.key(PKey::Char('D'), &[CTRL]);
    assert_eq!(r.entity_count(), count + 2);
    assert_eq!(r.selected().len(), 2, "the copies are selected");
    r.key(PKey::Char('Z'), &[CTRL]);
    assert_eq!(r.entity_count(), count, "one undo step");
    r.click_row("ent_gamma", &[]);
    r.key(PKey::Char('K'), &[CTRL]);
    r.type_text("duplicate");
    r.key(PKey::Enter, &[]);
    assert_eq!(r.entity_count(), count + 1);
    assert_eq!(bad_arguments(&r), Vec::<String>::new());
}

/// The cause: a project command the palette offers, with nothing selected, must run with the
/// arguments it is given there (none). One that needs arguments is either taken by a panel
/// that gives them or not offered at all.
#[test]
fn every_project_command_the_palette_offers_runs_without_an_argument_error() {
    let r = Rig::new("selcmd-every");
    let project = r.studio().shared().project.as_ref().unwrap();
    let catalog = r.studio().catalog_for_tests();
    let ctx = r.studio().context_for_tests().clone();
    let empty = Value::Struct(Vec::new());
    let mut needs_args: Vec<String> = Vec::new();
    for spec in project.dispatcher().specs() {
        let offered = catalog.availability(&spec.id, &ctx) == Availability::Enabled;
        if offered && spec.args.validate(&empty).is_err() {
            needs_args.push(spec.id.clone());
        }
    }
    let mut r = r;
    let mut failed = Vec::new();
    for id in &needs_args {
        let shown = search(&mut r, id);
        if !shown.contains(id) {
            continue;
        }
        r.key(PKey::Char('K'), &[CTRL]);
        r.type_text(id);
        r.settle();
        let first = r.studio().palette_results().first().cloned();
        if first.as_deref() != Some(id.as_str()) {
            r.key(PKey::Escape, &[]);
            continue;
        }
        let before = bad_arguments(&r).len();
        r.key(PKey::Enter, &[]);
        r.settle();
        if bad_arguments(&r).len() > before {
            failed.push(id.clone());
        }
    }
    assert_eq!(failed, Vec::<String>::new(), "{:?}", bad_arguments(&r));
}
