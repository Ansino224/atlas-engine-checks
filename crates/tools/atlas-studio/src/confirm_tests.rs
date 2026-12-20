//! One confirmation for actions the Studio cannot undo (package FB-3, studio-ux section 9.1): a
//! file or folder delete, a discard, an overwrite and a revert ask once in one dialog kind (the
//! title is the action, the body lists at most ten names then a count and the documents that
//! still name them, the buttons are Cancel and the action); a scene edit never asks, because
//! `Ctrl+Z` restores it. `Enter` confirms and `Escape` cancels, inside the dialog only.

use atlas_platform::{Key as PKey, PlatformEvent};
use atlas_reflect::Value;
use atlas_ui::UiNode;

use crate::project::{obj, text};
use crate::session::ThemeChoice;
use crate::strings::Lang;
use crate::studio_support::{key, Rig, CTRL, FRAME, SCENE};

/// The command that asks (run by a panel or an agent).
const CONFIRM: &str = "studio.confirm";
/// The dialog under the window's root (the one modal question of the shell).
const DIALOG: &str = "leave";
/// A command the tests confirm: it switches the interface language, which is easy to see.
const LANG: &str = "studio.lang";

fn at(r: &Rig, path: &[&str]) -> Option<UiNode> {
    let root = r.tree().root()?;
    r.under(root, path)
}

fn text_at(r: &Rig, path: &[&str]) -> Option<String> {
    at(r, path).and_then(|n| r.tree().text(n).map(str::to_owned))
}

/// The texts of the children of `path`, top to bottom.
fn lines_at(r: &Rig, path: &[&str]) -> Vec<String> {
    let Some(node) = at(r, path) else {
        return Vec::new();
    };
    let tree = r.tree();
    tree.children(node)
        .filter_map(|n| tree.text(n).map(str::to_owned))
        .collect()
}

/// The dialog is declared and shown.
fn asked(r: &Rig) -> bool {
    at(r, &[DIALOG]).is_some_and(|n| r.tree().is_visible(n) == Some(true))
}

fn names(list: &[&str]) -> Value {
    Value::List(list.iter().map(|n| text(n)).collect())
}

/// Runs `studio.confirm` as a panel or an agent does, then lets the shell take it.
fn confirm(r: &mut Rig, action: &str, list: &[&str], referrers: &[&str], then: &str, with: Value) {
    let args = obj(&[
        ("action", text(action)),
        ("names", names(list)),
        ("referrers", names(referrers)),
        ("then", text(then)),
        ("with", with),
    ]);
    let _ = r.s.app_mut().shared_mut().run(CONFIRM, args);
    // The shell takes queued commands with the next input (L-studio-59).
    for x in [600.0, 610.0] {
        r.events(&[PlatformEvent::MouseMove { x, y: 5.0 }]);
    }
    r.settle();
}

fn tap(r: &mut Rig, k: PKey) {
    r.s.frame(&[key(k, true), key(k, false)], FRAME);
    r.settle();
}

fn lang(r: &Rig) -> Lang {
    *r.studio().shared().lang
}

#[test]
fn confirm_lists_ten_names_then_a_count() {
    let mut r = Rig::new("confirm-ten");
    let many: Vec<String> = (1..=13).map(|i| format!("file{i:02}.png")).collect();
    let many: Vec<&str> = many.iter().map(String::as_str).collect();
    confirm(&mut r, "delete", &many, &[], LANG, obj(&[]));
    assert!(asked(&r), "a delete asks");
    assert_eq!(
        text_at(&r, &[DIALOG, "box", "title"]).as_deref(),
        Some("Delete 13 items?")
    );
    let shown = lines_at(&r, &[DIALOG, "box", "names"]);
    assert_eq!(shown.len(), 11, "ten names and the count: {shown:?}");
    assert_eq!(shown[..10], many[..10]);
    assert_eq!(shown[10], "3 more");
    let button = |name: &str| text_at(&r, &[DIALOG, "box", "actions", name]);
    assert_eq!(button("accept").as_deref(), Some("Delete"));
    assert_eq!(button("cancel").as_deref(), Some("Cancel"));
    tap(&mut r, PKey::Escape);

    // Exactly ten: no count; one: the name is the title and there is no list.
    confirm(&mut r, "delete", &many[..10], &[], LANG, obj(&[]));
    assert_eq!(lines_at(&r, &[DIALOG, "box", "names"]), many[..10]);
    tap(&mut r, PKey::Escape);
    confirm(&mut r, "revert", &["main.atl"], &[], LANG, obj(&[]));
    assert_eq!(
        text_at(&r, &[DIALOG, "box", "title"]).as_deref(),
        Some("Revert main.atl?")
    );
    assert!(at(&r, &[DIALOG, "box", "names"]).is_none());
    assert_eq!(
        text_at(&r, &[DIALOG, "box", "actions", "accept"]).as_deref(),
        Some("Revert")
    );
    tap(&mut r, PKey::Escape);
    assert_eq!(lang(&r), Lang::En, "every question was cancelled");
}

#[test]
fn confirm_names_the_documents_that_still_name_them() {
    let mut r = Rig::new("confirm-referrers");
    let referrers = ["scenes/main.atl", "scenes/other.atl"];
    confirm(&mut r, "delete", &["a.png"], &referrers, LANG, obj(&[]));
    assert_eq!(
        lines_at(&r, &[DIALOG, "box", "referrers"]),
        ["Used by", "scenes/main.atl", "scenes/other.atl"]
    );
    tap(&mut r, PKey::Escape);
    confirm(&mut r, "delete", &["a.png"], &[], LANG, obj(&[]));
    assert!(
        at(&r, &[DIALOG, "box", "referrers"]).is_none(),
        "none named"
    );
}

#[test]
fn enter_confirms_and_escape_cancels_inside_the_dialog_only() {
    let mut r = Rig::new("confirm-keys");
    r.click_row("ent_gamma", &[]);
    confirm(&mut r, "overwrite", &["a.png"], &[], LANG, obj(&[]));
    assert!(asked(&r));
    // Escape is the dialog's: it cancels and the selection behind it stays.
    tap(&mut r, PKey::Escape);
    assert!(!asked(&r), "Escape cancels");
    assert_eq!(lang(&r), Lang::En, "nothing ran");
    assert_eq!(r.selected(), ["ent_gamma"], "Escape stayed in the dialog");

    // No shortcut runs under it: Ctrl+Z does not undo behind the question.
    r.key(PKey::Delete, &[]);
    r.settle();
    let deleted = r.scene_text();
    confirm(&mut r, "discard", &["main.atl"], &[], LANG, obj(&[]));
    r.key(PKey::Char('Z'), &[CTRL]);
    r.settle();
    assert!(asked(&r), "the question still asks");
    assert_eq!(r.scene_text(), deleted, "no undo under the dialog");

    // Enter confirms: the asked command runs once and the dialog closes.
    tap(&mut r, PKey::Enter);
    assert!(!asked(&r), "Enter answers");
    assert_eq!(lang(&r), Lang::Es, "the command ran");
    tap(&mut r, PKey::Enter);
    assert_eq!(lang(&r), Lang::Es, "once");
}

#[test]
fn an_undoable_edit_never_asks() {
    let mut r = Rig::new("confirm-undoable");
    let before = r.entity_count();
    // The Delete key on an entity removes it at once: Ctrl+Z is its second chance.
    r.click_row("ent_gamma", &[]);
    r.key(PKey::Delete, &[]);
    r.settle();
    assert!(!asked(&r), "an entity delete opens no dialog");
    assert_eq!(r.entity_count(), before - 1);
    r.key(PKey::Char('Z'), &[CTRL]);
    r.settle();
    assert_eq!(r.scene_text(), SCENE, "undone");

    // Asked through the confirmation, an undoable command still runs without a question.
    let with = obj(&[("id", text("ent_alpha"))]);
    confirm(
        &mut r,
        "delete",
        &["Alpha"],
        &[],
        "scene.entity.delete",
        with,
    );
    assert!(!asked(&r), "an undoable command never asks");
    assert!(r.entity_name("ent_alpha").is_none(), "it ran at once");
    r.key(PKey::Char('Z'), &[CTRL]);
    r.settle();
    assert_eq!(r.scene_text(), SCENE, "and Ctrl+Z restores it");
}

#[test]
fn a_window_close_answers_the_confirmation_with_cancel() {
    let mut r = Rig::new("confirm-close");
    confirm(&mut r, "delete", &["a.png"], &[], LANG, obj(&[]));
    assert!(asked(&r));
    let mut closed =
        r.s.frame(&[PlatformEvent::CloseRequested], FRAME)
            .close_requested;
    for _ in 0..3 {
        closed |= r.s.frame(&[], FRAME).close_requested;
    }
    assert!(closed, "nothing unsaved: the Studio closes");
    assert_eq!(lang(&r), Lang::En, "the asked command did not run");
}

#[test]
fn the_confirmation_matches_its_golden_pictures() {
    let referrers = ["scenes/main.atl"];
    let files = [
        "textures/stone.png",
        "textures/grass.png",
        "models/crate.glb",
    ];
    for (lang, name) in [
        (Lang::En, "studio_confirm_en_dark"),
        (Lang::Es, "studio_confirm_es_dark"),
    ] {
        let test = format!("confirm-golden-{name}");
        let mut r = Rig::with(&test, SCENE, (1280, 720), lang, ThemeChoice::Dark);
        confirm(&mut r, "delete", &files, &referrers, LANG, obj(&[]));
        assert!(asked(&r));
        crate::tests::golden(name, &r.s.png());
    }
}
