//! Sizes (CU-1, the panel part of SA-7): the columns keep their width, a splitter resets, and no
//! panel header is cut in a small window or at a large scale.

use atlas_platform::{ButtonState, PlatformEvent};
use atlas_ui::UiNode;

use crate::docking_tests::{
    at, card, child, drag, grip, left, near, part, rect, release, run, tabs, text, to,
};
use crate::panels::{console, files, hierarchy, inspector};
use crate::session::{Session, SessionOptions, ThemeChoice};
use crate::shell::LAYOUT_FILE;
use crate::strings::Lang;
use crate::studio_support::{components, options, Folder, Rig, FRAME, SCENE};
use crate::viewport::panel as viewport;

#[test]
fn columns_keep_their_width_when_the_window_grows() {
    let mut r = Rig::new("dock-grow");
    let widths = |r: &Rig| {
        (
            card(r, hierarchy::ID).w,
            card(r, inspector::ID).w,
            card(r, console::ID).h,
        )
    };
    let before = widths(&r);
    let view = card(&r, viewport::ID);
    r.events(&[PlatformEvent::Resized {
        width: 1920,
        height: 1080,
    }]);
    r.settle();
    assert_eq!(widths(&r), before, "the columns and the console stay");
    let grown = card(&r, viewport::ID);
    assert!(near(grown.w, view.w + 640.0) && near(grown.h, view.h + 360.0));
    // Small: the view gives its room first, then the columns shrink, nobody under its minimum.
    r.events(&[PlatformEvent::Resized {
        width: 640,
        height: 420,
    }]);
    r.settle();
    let ids = [
        hierarchy::ID,
        files::ID,
        viewport::ID,
        console::ID,
        inspector::ID,
    ];
    for id in ids {
        let c = card(&r, id);
        assert!(c.w >= 159.0 && c.h >= 71.0, "{id}: {c:?}");
        assert!(c.x >= 5.0 && c.x + c.w <= 635.0, "{id} is cut: {c:?}");
        assert!(c.y + c.h <= 420.0 - 24.0 - 5.0, "{id} is cut: {c:?}");
    }
    r.events(&[PlatformEvent::Resized {
        width: 1280,
        height: 720,
    }]);
    r.settle();
    assert_eq!(widths(&r), before, "and come back");
    // A panel moved beside a column keeps its width too.
    let (from, over) = (grip(&r, console::ID), at(card(&r, inspector::ID), 0.1, 0.5));
    drag(&mut r, from, over);
    let c = card(&r, console::ID).w;
    r.events(&[PlatformEvent::Resized {
        width: 1600,
        height: 720,
    }]);
    r.settle();
    assert!(near(card(&r, console::ID).w, c));
}

#[test]
#[expect(
    clippy::many_single_char_names,
    reason = "one letter per panel keeps the geometry readable"
)]
fn a_double_click_on_a_splitter_resets_it() {
    let mut r = Rig::new("dock-splitter");
    let divider = |r: &Rig| {
        let n =
            r.s.node(&["studio", crate::chrome::BODY, crate::chrome::DOCK, "d0"])
                .unwrap();
        r.centre(n)
    };
    let (x, y) = divider(&r);
    r.s.frame(&[to(x, y), left(ButtonState::Pressed)], FRAME);
    r.s.frame(&[to(x + 120.0, y)], FRAME);
    release(&mut r);
    assert!(near(card(&r, hierarchy::ID).w, 390.0));
    let (x, y) = divider(&r);
    r.s.frame(&[to(x, y), left(ButtonState::Pressed)], FRAME);
    r.s.frame(&[left(ButtonState::Released)], FRAME);
    r.s.frame(&[left(ButtonState::Pressed)], FRAME);
    r.s.frame(&[left(ButtonState::Released)], FRAME);
    r.settle();
    assert!(near(card(&r, hierarchy::ID).w, 270.0));
    let saved = std::fs::read_to_string(r.dir.path().join(LAYOUT_FILE)).unwrap();
    assert_eq!(saved, text(&r), "kept");
    // Two panes that have no size of their own share.
    let n =
        r.s.node(&[
            "studio",
            crate::chrome::BODY,
            crate::chrome::DOCK,
            "p0",
            "d0",
        ])
        .unwrap();
    let (x, y) = r.centre(n);
    r.s.frame(&[to(x, y), left(ButtonState::Pressed)], FRAME);
    r.s.frame(&[to(x, y - 100.0)], FRAME);
    release(&mut r);
    let n =
        r.s.node(&[
            "studio",
            crate::chrome::BODY,
            crate::chrome::DOCK,
            "p0",
            "d0",
        ])
        .unwrap();
    let (x, y) = r.centre(n);
    for _ in 0..2 {
        r.s.frame(&[to(x, y), left(ButtonState::Pressed)], FRAME);
        r.s.frame(&[left(ButtonState::Released)], FRAME);
    }
    r.settle();
    let (h, f) = (card(&r, hierarchy::ID).h, card(&r, files::ID).h);
    assert!((h / f - 1.5).abs() < 0.02, "3 to 2 again: {h} {f}");
}

/// Every shown header holds its parts whole: the grip, each tab with its title, the buttons.
fn headers_hold_everything(r: &Rig, label: &str) {
    for id in r.studio().panels().dock().panels() {
        let Some(slot) = r.slot(id) else { continue };
        if r.tree().is_visible(slot) != Some(true) {
            continue;
        }
        let header = r.under(slot, &["header"]).unwrap();
        let whole = rect(r, header);
        let mut stack: Vec<UiNode> = r.tree().children(header).collect();
        while let Some(n) = stack.pop() {
            let c = rect(r, n);
            assert!(
                c.x >= whole.x - 0.5 && c.x + c.w <= whole.x + whole.w + 0.5,
                "{label} {id}: {c:?} leaves {whole:?} ({:?})",
                r.tree().text(n)
            );
            if let Some(p) = r.tree().parent(n).filter(|p| *p != header) {
                let outer = rect(r, p);
                assert!(
                    c.x + c.w <= outer.x + outer.w + 0.5,
                    "{label} {id}: {:?} is cut in its tab",
                    r.tree().text(n)
                );
            }
            stack.extend(r.tree().children(n));
        }
    }
}

/// The console's own parts of its header end before the panel's menu button.
fn console_bar_stays_off_the_menu(r: &Rig, label: &str) {
    let panel = r.panel(console::ID).unwrap();
    let bar = r.under(panel, &[console::FILTER]).unwrap();
    let more = rect(r, part(r, console::ID, "more"));
    for n in r.tree().children(bar) {
        let c = rect(r, n);
        assert!(c.x + c.w <= more.x + 0.5, "{label}: {c:?} over {more:?}");
    }
}

#[test]
fn tabs_that_do_not_fit_go_to_a_menu() {
    let mut r = Rig::new("dock-tabs");
    for id in [files::ID, console::ID, inspector::ID, viewport::ID] {
        run(
            &mut r,
            "studio.panel.move",
            &[("panel", id), ("to", "tab"), ("target", hierarchy::ID)],
        );
    }
    // All in one stack the width of the window: they fit.
    assert_eq!(tabs(&r, viewport::ID).len(), 5);
    headers_hold_everything(&r, "wide");
    // A narrow stack: some fold into the menu, the one in front stays.
    run(
        &mut r,
        "studio.panel.move",
        &[("panel", viewport::ID), ("to", "right")],
    );
    run(&mut r, "studio.panel.activate", &[("panel", console::ID)]);
    r.events(&[PlatformEvent::Resized {
        width: 440,
        height: 640,
    }]);
    r.settle();
    headers_hold_everything(&r, "narrow");
    let shown = tabs(&r, console::ID);
    assert!(
        shown.contains(&console::ID) && shown.len() < 4,
        "in {:?}: {shown:?}",
        card(&r, console::ID)
    );
    let hidden = [hierarchy::ID, files::ID, inspector::ID]
        .into_iter()
        .find(|id| !shown.contains(id))
        .unwrap();
    r.click_node(part(&r, console::ID, "tabs"), &[]);
    let menu = r.s.node(&["studio", "panelmenu"]).unwrap();
    assert_eq!(r.tree().is_visible(menu), Some(true));
    let item = child(&r, menu, &hidden.replace('.', "_")).expect("the hidden tab");
    r.click_node(item, &[]);
    r.settle();
    assert!(tabs(&r, hidden).contains(&hidden), "in front now");
    assert!(rect(&r, r.slot(hidden).unwrap()).w > 100.0);
    headers_hold_everything(&r, "after the menu");
}

#[test]
#[expect(
    clippy::many_single_char_names,
    reason = "one letter per panel keeps the geometry readable"
)]
fn no_header_is_cut_in_a_small_window_or_at_a_large_scale() {
    for (size, scale) in [
        ((1024, 640), 1.0),
        ((1024, 640), 1.5),
        ((1280, 720), 1.5),
        ((1280, 720), 2.0),
        ((1024, 640), 2.0),
    ] {
        for lang in [Lang::En, Lang::Es] {
            let dir = Folder::project("dock-small", SCENE);
            let mut s = Session::studio(
                crate::tests::bridge(),
                &SessionOptions {
                    size,
                    scale,
                    lang,
                    theme: ThemeChoice::Dark,
                },
            );
            s.app_mut().set_components(components());
            s.app_mut().open(dir.path()).unwrap();
            let mut r = Rig { s, dir };
            r.settle();
            headers_hold_everything(&r, &format!("{size:?} at {scale}"));
            console_bar_stays_off_the_menu(&r, &format!("{size:?} at {scale} {lang:?}"));
            let w = size.0 as f32 / scale as f32;
            let h = size.1 as f32 / scale as f32;
            for id in r.studio().panels().dock().panels() {
                let c = card(&r, id);
                assert!(
                    c.x + c.w <= w - 5.0 && c.y + c.h <= h - 24.0 - 5.0,
                    "{size:?} at {scale}: {id} {c:?}"
                );
            }
        }
    }
}

#[test]
fn a_long_scene_name_is_shortened_in_its_tab() {
    let dir = Folder::project("dock-long-name", SCENE);
    let long = "scenes/a_scene_with_a_name_that_is_far_too_long_for_a_tab.atl";
    std::fs::copy(dir.path().join("scenes/main.atl"), dir.path().join(long)).unwrap();
    let mut s = Session::studio(
        crate::tests::bridge(),
        &options((1280, 720), Lang::En, ThemeChoice::Dark),
    );
    s.app_mut().set_components(components());
    s.app_mut().open(dir.path()).unwrap();
    let mut r = Rig { s, dir };
    r.settle();
    run(&mut r, "studio.scene.open", &[("path", long)]);
    r.settle();
    r.events(&[PlatformEvent::Resized {
        width: 660,
        height: 640,
    }]);
    r.settle();
    headers_hold_everything(&r, "a long name");
    let name = child(
        &r,
        part(&r, viewport::ID, &format!("tab:{}", viewport::ID)),
        "name",
    )
    .unwrap();
    let shown = r.tree().text(name).unwrap_or("").to_owned();
    assert!(
        shown.starts_with("a_sc") && shown.ends_with('\u{2026}'),
        "{shown}"
    );
}

/// What the console's bar drops in a narrow header is in the panel's menu.
#[test]
fn the_console_menu_has_what_its_bar_drops() {
    let mut r = Rig::with(
        "dock-console",
        SCENE,
        (1024, 640),
        Lang::En,
        ThemeChoice::Dark,
    );
    let e = atlas_core::err!(crate::errors::NO_SUCH_VERSION, version = "v9");
    r.s.app_mut()
        .shared_mut()
        .report(crate::panel::Diagnostic::of(&e, None));
    r.settle();
    let lines = |r: &Rig| {
        let panel = r.panel(console::ID).unwrap();
        r.under(panel, &[console::LIST])
            .map_or(0, |l| r.tree().children(l).count())
    };
    let chip = |r: &Rig| {
        let panel = r.panel(console::ID).unwrap();
        r.under(panel, &[console::FILTER, "errors"])
    };
    // Copy-all and clear are gone from the bar; the chips stay, and the menu has them too.
    assert!(chip(&r).is_some() && lines(&r) == 1);
    let panel = r.panel(console::ID).unwrap();
    assert!(r
        .under(panel, &[console::FILTER, console::COPY_ALL])
        .is_none());
    let choose = |r: &mut Rig, item: &str| {
        r.click_node(part(r, console::ID, "more"), &[]);
        let menu = r.s.node(&["studio", "panelmenu"]).unwrap();
        let item = child(r, menu, item).unwrap_or_else(|| panic!("no {item}"));
        r.click_node(item, &[]);
        r.settle();
    };
    choose(&mut r, "console_copy_all");
    let copied = r.s.app_mut().clipboard_for_tests().unwrap_or_default();
    assert!(copied.contains("ATL-STUDIO-0004"), "{copied}");
    choose(&mut r, "console_show_errors");
    assert_eq!(lines(&r), 0, "hidden");
    choose(&mut r, "console_show_errors");
    assert_eq!(lines(&r), 1);
    choose(&mut r, "console_show_problems");
    assert_eq!(lines(&r), 0, "the problems");
    choose(&mut r, "console_show_problems");
    choose(&mut r, "console_clear");
    assert!(r.studio().shared().diagnostics.is_empty());
}
