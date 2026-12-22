//! The idle frame follows changes (performance audit AP-01 to AP-03): a frame where nothing
//! happened asks the project nothing, declares nothing and walks no node, and a frame where
//! something happened (a click, typing, an agent's edit) shows it in that same frame.

use atlas_command::Actor;
use atlas_platform::{ButtonState, MouseButton, PlatformEvent};
use atlas_ui_host::script::frames;
use atlas_ui_host::FrameReport;

use crate::panels::{hierarchy, inspector};
use crate::project::{obj, text};
use crate::studio_support::{Rig, FRAME};

/// The events of a left click at the centre of `node`.
fn click_at(r: &Rig, node: atlas_ui::UiNode) -> Vec<PlatformEvent> {
    let (x, y) = r.centre(node);
    vec![
        PlatformEvent::MouseMove {
            x: f64::from(x),
            y: f64::from(y),
        },
        PlatformEvent::MouseButton {
            button: MouseButton::Left,
            state: ButtonState::Pressed,
        },
        PlatformEvent::MouseButton {
            button: MouseButton::Left,
            state: ButtonState::Released,
        },
    ]
}

fn runs(r: &Rig) -> u64 {
    r.studio()
        .shared()
        .project
        .as_ref()
        .map_or(0, crate::project::Project::commands_run)
}

fn idle(r: &mut Rig, n: usize) -> Vec<FrameReport> {
    (0..n).map(|_| r.s.frame(&[], FRAME)).collect()
}

#[test]
fn idle_frame_does_not_hash_the_scene() {
    let mut r = Rig::new("idle-hash");
    let before = runs(&r);
    idle(&mut r, 5);
    assert_eq!(runs(&r), before, "an idle frame runs no project command");
    // The status bar still knows whether the scene is unsaved: from the hash kept per revision.
    assert!(!r.studio().shared().project.as_ref().unwrap().is_dirty());
}

#[test]
fn panels_declare_only_when_inputs_change() {
    let mut r = Rig::new("idle-declare");
    let declared = r.studio().panels().declared();
    let reports = idle(&mut r, 5);
    assert_eq!(r.studio().panels().declared(), declared, "idle frames");
    assert!(reports.iter().all(|f| f.declared == 0));
    // A click is an input: the panels declare in that frame.
    let row = r.row("ent_alpha");
    let name = r.under(row, &["name"]).unwrap();
    let click = click_at(&r, name);
    let report = r.s.frame(&click, FRAME);
    assert!(report.declared > 0);
    assert!(r.studio().panels().declared() > declared);
    // An agent's edit reaches the panels through the project's revision notice.
    r.s.frame(&[], FRAME);
    let quiet = r.studio().panels().declared();
    let agent = Actor::agent("helper").unwrap();
    {
        let p = r.s.app_mut().shared_mut().project.as_mut().unwrap();
        p.grant_edit(&agent);
        p.run_as(
            &agent,
            "scene.entity.rename",
            obj(&[("id", text("ent_gamma")), ("name", text("Delta"))]),
        )
        .unwrap();
    }
    let report = r.s.frame(&[], FRAME);
    assert!(report.declared > 0);
    assert!(r.studio().panels().declared() > quiet);
    assert_eq!(r.names(), ["World", "Alpha", "Beta", "Delta"]);
}

#[test]
fn panels_do_not_clone_scene_data_each_frame() {
    let mut r = Rig::new("idle-clone");
    // What the panels keep after a declaration is what binding needs, not a copy of the tree
    // they handed to the host.
    assert_eq!(r.studio().panels().kept_decl_nodes(), 0);
    let wheel = frames("move 116 286; wheel 0 40", 1.0).unwrap();
    for step in wheel {
        r.s.frame(&step.events, FRAME);
    }
    assert_eq!(r.studio().panels().kept_decl_nodes(), 0);
    // One more frame declares over the scroll's layout; then nothing is declared.
    assert!(r.s.frame(&[], FRAME).declared > 0);
    let reports = idle(&mut r, 3);
    assert!(reports.iter().all(|f| f.declared == 0), "nothing declared");
    assert!(reports
        .iter()
        .all(|f| f.reconcile == atlas_ui::ReconcileStats::default()));
}

#[test]
fn typing_and_selection_update_in_the_same_frame() {
    let mut r = Rig::new("same-frame");
    idle(&mut r, 2);
    // One frame with the click: the inspector shows the entity in that frame.
    let row = r.row("ent_alpha");
    let name = r.under(row, &["name"]).unwrap();
    let click = click_at(&r, name);
    r.s.frame(&click, FRAME);
    assert_eq!(r.selected(), ["ent_alpha"]);
    let panel = r.panel(inspector::ID).expect("inspector");
    let field = r
        .under(panel, &[inspector::HEAD, inspector::NAME_ROW])
        .expect("the name field in the click's frame");
    assert_eq!(
        r.studio().fields_text_for_tests(r.tree(), field).as_deref(),
        Some("Alpha")
    );
    // Focus the field, then one frame with typed text: the field shows it in that frame.
    let focus = click_at(&r, field);
    r.s.frame(&focus, FRAME);
    idle(&mut r, 2);
    r.s.frame(&[PlatformEvent::Text("Z".to_owned())], FRAME);
    let field = r
        .under(
            r.panel(inspector::ID).unwrap(),
            &[inspector::HEAD, inspector::NAME_ROW],
        )
        .unwrap();
    let shown = r.studio().fields_text_for_tests(r.tree(), field).unwrap();
    assert!(shown.contains('Z'), "{shown}");
    // The hierarchy row of the selection is drawn selected in the click's frame too.
    assert!(r.studio().panels().is_open(hierarchy::ID));
}

/// At a 110 percent interface (a scale a 32-bit float cannot hold) the Studio keeps its whole
/// picture through idle frames and a hover: the menu bar does not vanish until the pointer
/// passes over it (owner, 2026-12-11).
#[test]
fn the_whole_studio_shows_in_every_frame_at_110_percent() {
    let mut r = Rig::new("idle-scale");
    r.s.frame(&[PlatformEvent::ScaleChanged(1.1)], FRAME);
    r.settle();
    let first = r.s.host().surface().clone();
    assert_eq!(first.pixel(2, 2)[3], 255, "the menu bar is drawn");
    for report in idle(&mut r, 2) {
        assert!(report.damage.is_empty(), "{:?}", report.damage);
    }
    assert!(
        r.s.host().surface().data == first.data,
        "idle frames keep the picture"
    );
    let report =
        r.s.frame(&[PlatformEvent::MouseMove { x: 8.0, y: 8.0 }], FRAME);
    let after = r.s.host().surface();
    let inside = |x: u32, y: u32| {
        let (x, y) = (i32::try_from(x).unwrap(), i32::try_from(y).unwrap());
        report
            .damage
            .iter()
            .any(|d| x >= d.x && y >= d.y && x < d.x + d.w && y < d.y + d.h)
    };
    let kept = (0..after.height)
        .flat_map(|y| (0..after.width).map(move |x| (x, y)))
        .all(|(x, y)| inside(x, y) || first.pixel(x, y) == after.pixel(x, y));
    assert!(kept, "a hover changes nothing outside its damage");
}

#[test]
fn idle_frame_at_50k_entities_under_budget() {
    use crate::profile::scale_flat as flat;
    let dir = std::env::temp_dir().join(format!("atlas-studio-idle-50k-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    atlas_project::create_project(&dir).unwrap();
    flat::write_scene(&dir, 50_000, flat::SEED).unwrap();
    let options = crate::studio_support::options(
        (1280, 720),
        crate::strings::Lang::En,
        crate::session::ThemeChoice::Dark,
    );
    let mut s = crate::session::Session::studio(crate::tests::bridge(), &options);
    s.app_mut().open(&dir).unwrap();
    for _ in 0..3 {
        s.frame(&[], FRAME);
    }
    let count = |s: &crate::session::Session<crate::shell::Studio>| {
        (
            s.app().panels().declared(),
            s.app()
                .shared()
                .project
                .as_ref()
                .map_or(0, crate::project::Project::commands_run),
        )
    };
    let before = count(&s);
    let reports: Vec<FrameReport> = (0..10).map(|_| s.frame(&[], FRAME)).collect();
    let after = count(&s);
    drop(s);
    let _ = std::fs::remove_dir_all(&dir);
    // The budget of an idle frame, counted: no declaration, no project command, no node walked
    // by the host, nothing reconciled, nothing painted.
    assert_eq!(after, before, "(panel declarations, project commands)");
    for f in &reports {
        assert_eq!(f.declared, 0);
        assert_eq!(f.walked, 0);
        assert_eq!(f.reconcile, atlas_ui::ReconcileStats::default());
        assert!(f.damage.is_empty());
    }
}
