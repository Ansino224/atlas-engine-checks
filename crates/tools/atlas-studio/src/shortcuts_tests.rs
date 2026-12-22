//! The Files shortcuts and the Keyboard Shortcuts list (package FB-4, studio-ux section 9.1):
//! each key of Files is a registered command that acts while Files has the focus, `F2` renames
//! in Files and in the Hierarchy, Help > Keyboard Shortcuts lists every registered key from the
//! registry and finds a command by a word of its name, and no two commands share a key in one
//! context.

use std::collections::{BTreeMap, BTreeSet};

use atlas_platform::Key as PKey;
use atlas_ui::commands::{BindingTable, Context, Layer};

use crate::commands::{bindings, shortcut_rows, studio_dispatcher, SHORTCUTS};
use crate::files_tests::{listed, rig, row};
use crate::panel::PanelHost;
use crate::panels::{builtin, files, hierarchy};
use crate::project::obj;
use crate::studio_support::{Rig, CTRL, SHIFT};

/// Every key of the Studio and of the open project, as the shell binds them.
fn table(r: &Rig) -> BindingTable {
    let studio = studio_dispatcher(&PanelHost::new(builtin())).expect("registers");
    let project = r.studio().shared().project.as_ref().unwrap();
    let (table, bad) = bindings(project.dispatcher().specs().chain(studio.specs()));
    assert_eq!(bad, Vec::<String>::new());
    table
}

fn click(r: &mut Rig, path: &str, held: &[PKey]) {
    let node = row(r, path).unwrap_or_else(|| panic!("no row {path}"));
    let name = r.under(node, &["name"]).unwrap_or(node);
    r.click_node(name, held);
}

/// Whether the Files row of `path` shows its rename field.
fn files_renaming(r: &Rig, path: &str) -> bool {
    row(r, path).is_some_and(|n| r.under(n, &[files::RENAME_FIELD]).is_some())
}

#[test]
fn f2_renames_in_files_and_hierarchy() {
    let mut r = rig("fb4-f2");
    listed(&mut r, "notes/todo.txt");
    click(&mut r, "notes/todo.txt", &[]);
    r.key(PKey::F(2), &[]);
    r.settle();
    assert!(files_renaming(&r, "notes/todo.txt"), "F2 in Files");
    r.key(PKey::Escape, &[]);
    r.settle();
    // In the Hierarchy F2 renames the selected entity in place.
    r.click_row("ent_noise", &[]);
    r.key(PKey::F(2), &[]);
    r.settle();
    let entity = r.row("ent_noise");
    assert!(
        r.under(entity, &[hierarchy::RENAME]).is_some(),
        "F2 in the Hierarchy"
    );
    assert!(!files_renaming(&r, "notes/todo.txt"));
}

#[test]
fn the_files_keys_run_their_commands_in_files() {
    let mut r = rig("fb4-keys");
    listed(&mut r, "notes/todo.txt");
    click(&mut r, "notes/todo.txt", &[]);
    // Ctrl+Shift+C copies the path; Ctrl+D makes a copy beside it.
    r.key(PKey::Char('C'), &[CTRL, SHIFT]);
    assert_eq!(
        r.s.app_mut().clipboard_for_tests().as_deref(),
        Some("notes/todo.txt")
    );
    r.key(PKey::Char('D'), &[CTRL]);
    listed(&mut r, "notes/todo copy.txt");
    assert_eq!(
        std::fs::read_to_string(r.dir.path().join("notes/todo copy.txt")).unwrap(),
        "nothing"
    );
    // Ctrl+Shift+N makes a folder beside the selected file and names it in place; the
    // Hierarchy's Create, on the same key, does not run.
    let entities = r.entity_count();
    click(&mut r, "notes/todo.txt", &[]);
    r.key(PKey::Char('N'), &[CTRL, SHIFT]);
    assert!(r.dir.path().join("notes/folder").is_dir());
    assert_eq!(r.entity_count(), entities, "no entity was made");
}

#[test]
fn every_registered_key_is_in_the_shortcut_list() {
    let r = rig("fb4-list");
    let table = table(&r);
    let title = |id: &str| r.studio().shared().text(&format!("cmd.{id}"), &[]);
    let rows = shortcut_rows(&table, &title, "");
    let mut keys: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    for row in &rows {
        assert!(!row.keys.is_empty(), "{row:?}");
        assert!(
            keys.insert(&row.command, BTreeSet::new()).is_none(),
            "one row per command"
        );
        keys.get_mut(row.command.as_str())
            .unwrap()
            .extend(row.keys.iter().cloned());
    }
    let mut registered = 0;
    for b in table
        .entries()
        .iter()
        .filter(|b| b.layer == Layer::Default && !b.remove)
    {
        registered += 1;
        let listed = keys.get(b.command.as_str());
        assert!(
            listed.is_some_and(|k| k.contains(&b.sequence.to_string())),
            "{} {} is not in the list",
            b.command,
            b.sequence
        );
    }
    let shown: usize = rows.iter().map(|r| r.keys.len()).sum();
    assert_eq!(shown, registered, "one key shown per registered key");
    for (id, key) in [
        (files::DELETE, "Delete"),
        (files::RENAME, "F2"),
        (files::DUPLICATE, "Ctrl+D"),
        (files::COPY_PATH, "Ctrl+Shift+C"),
        (files::SHOW_IN_FOLDER, "Ctrl+Alt+R"),
        (files::NEW_FOLDER, "Ctrl+Shift+N"),
        (files::SELECT_ALL, "Ctrl+A"),
    ] {
        assert!(keys[id].contains(key), "{id} {key}");
    }
    // A word of a command's name finds it; a word of nothing finds none.
    let found = shortcut_rows(&table, &title, "path");
    assert!(
        found.iter().any(|row| row.command == files::COPY_PATH),
        "{found:?}"
    );
    assert!(found.len() < rows.len());
    assert!(shortcut_rows(&table, &title, "zzzz-none").is_empty());
}

#[test]
fn help_opens_the_keyboard_shortcuts_list() {
    let mut r = rig("fb4-help");
    let _ = r.s.app_mut().shared_mut().run(SHORTCUTS, obj(&[]));
    r.settle();
    r.settle();
    assert!(r.studio().palette_open(), "the list opens");
    let listed = r.studio().palette_results().to_vec();
    assert!(listed.contains(&files::COPY_PATH.to_owned()), "{listed:?}");
    assert!(listed.contains(&crate::commands::PALETTE.to_owned()));
}

/// The contexts a key can be pressed in: each panel focused or none, the run stopped, running
/// or paused, with a project, a selection and a pressed file.
fn contexts() -> Vec<Context> {
    let focus = [
        None,
        Some(hierarchy::ID),
        Some(crate::viewport::panel::ID),
        Some(crate::panels::inspector::ID),
        Some(crate::panels::console::ID),
        Some(files::ID),
        Some(crate::panels::game::ID),
    ];
    let mut out = Vec::new();
    for f in focus {
        for play in ["stopped", "running", "paused"] {
            let mut ctx = Context::new();
            for key in [
                "project.open",
                "selection.any",
                "undo.any",
                "dialogs.any",
                "files.row",
                "files.scene",
            ] {
                ctx.set_bool(key, true);
            }
            ctx.set_str("play.state", play);
            if let Some(f) = f {
                ctx.set_str("panel.focused", f);
            }
            out.push(ctx);
        }
    }
    out
}

#[test]
fn no_two_commands_share_a_key_in_a_context() {
    let r = rig("fb4-share");
    let table = table(&r);
    let entries: Vec<_> = table
        .entries()
        .iter()
        .filter(|b| b.layer == Layer::Default && !b.remove && b.scope.is_none())
        .collect();
    for ctx in contexts() {
        let mut by_key: BTreeMap<String, BTreeSet<&str>> = BTreeMap::new();
        for b in &entries {
            if b.when.as_ref().is_none_or(|w| w.eval(&ctx)) {
                by_key
                    .entry(b.sequence.to_string())
                    .or_default()
                    .insert(&b.command);
            }
        }
        for (key, commands) in by_key {
            assert!(commands.len() == 1, "{key} runs {commands:?} in {ctx:?}");
        }
    }
}
