//! The Studio's window while its size changes (owner's report: white parts): the frame of a new
//! size is shown at that size, in the same frame, and what lies behind it has the theme's colour.
//! The window is `atlas_rhi::TestWindow` on a software device; the real window's colour and its
//! counts are checked by hand with `--stats`.

use atlas_platform::{FrameDriver, PlatformEvent};
use atlas_rhi::{Gpu, SurfaceFault, TestWindow};
use atlas_ui_style::{ColorRole, Theme};

use super::resize::background;
use super::tests::{step, windowless};
use super::StudioWindow;
use crate::session::{Session, ThemeChoice};
use crate::strings::Lang;
use crate::studio_support::options;

const SIZE: (u32, u32) = (900, 600);

/// The Studio in a test's window; `None` with a message on a machine without the software adapter.
fn studio() -> Option<(StudioWindow, FrameDriver, TestWindow)> {
    let session = Session::studio(
        crate::tests::bridge(),
        &options(SIZE, Lang::En, ThemeChoice::Dark),
    );
    let (mut app, window) = (windowless(session), TestWindow::new());
    let opened = window.clone();
    app.start_graphics(Box::new(move |_| {
        Ok((Gpu::headless_software()?, opened.surface(SIZE)))
    }));
    if let Some(e) = app.failure.borrow().as_ref() {
        assert!(e.contains("ATL-RHI-0001"), "{e}");
        eprintln!("skipping GPU test: {e}");
        return None;
    }
    let mut driver = FrameDriver::new(SIZE, 1.0);
    step(&mut app, &mut driver, &[], 5);
    Some((app, driver, window))
}

/// One frame with the window at `size`; what the window shows after it.
fn resized(
    (app, driver, window): (&mut StudioWindow, &mut FrameDriver, &TestWindow),
    (width, height): (u32, u32),
) -> Vec<u8> {
    let event = PlatformEvent::Resized { width, height };
    step(app, driver, &[event], 1);
    assert!(app.failure.borrow().is_none());
    window.picture(&app.gfx.as_ref().unwrap().gpu).unwrap()
}

#[test]
fn the_frame_of_a_new_size_is_shown_whole_in_that_frame() {
    let Some((mut app, mut driver, window)) = studio() else {
        return;
    };
    for (n, size) in [(940, 600), (940, 660), (1000, 700), (860, 560), (900, 600)]
        .into_iter()
        .enumerate()
    {
        // Every second size finds its images outdated, as a window still moving does.
        if n % 2 == 1 {
            window.fault(SurfaceFault::Outdated);
        }
        let pixels = resized((&mut app, &mut driver, &window), size);
        let (wide, high) = (size.0 as usize, size.1 as usize);
        assert_eq!(pixels.len(), wide * high * 4, "{size:?}");
        let pixel = |x: usize, y: usize| &pixels[(y * wide + x) * 4..][..3];
        // The edges that just appeared are the interface's: neither white nor never drawn.
        let right = (0..high).map(|y| pixel(wide - 1, y));
        let bottom = (0..wide).map(|x| pixel(x, high - 1));
        for p in right.chain(bottom) {
            assert!(p != [255; 3] && p != [0; 3], "{size:?}: {p:?}");
        }
    }
    assert_eq!(app.stats.unshown, 0);
}

#[test]
fn a_new_size_that_was_not_shown_is_counted() {
    let Some((mut app, mut driver, window)) = studio() else {
        return;
    };
    window.fault(SurfaceFault::Timeout);
    resized((&mut app, &mut driver, &window), (940, 640));
    assert_eq!(app.stats.unshown, 1);
    step(&mut app, &mut driver, &[], 2);
    assert_eq!(app.stats.unshown, 1, "the next frame shows it");
    // A minimised window has nothing to show.
    resized((&mut app, &mut driver, &window), (0, 0));
    assert_eq!(app.stats.unshown, 1);
}

#[test]
fn what_lies_behind_the_interface_has_the_themes_colour() {
    for (choice, theme) in [
        (ThemeChoice::Dark, Theme::studio()),
        (ThemeChoice::Light, Theme::light()),
    ] {
        let app = theme.color(ColorRole::BgApp);
        assert_eq!(background(choice), [app.r, app.g, app.b], "{choice:?}");
    }
    assert_ne!(
        background(ThemeChoice::Dark),
        background(ThemeChoice::Light)
    );
}

/// The window is given its colour at the start and at a change of the theme, not at every frame.
#[test]
fn the_colour_behind_is_given_when_it_changes() {
    let session = Session::studio(
        crate::tests::bridge(),
        &options(SIZE, Lang::En, ThemeChoice::Light),
    );
    let mut app = windowless(session);
    let light = background(ThemeChoice::Light);
    assert_eq!(app.new_background(), Some(light));
    assert_eq!(app.new_background(), None);
    app.behind = Some(background(ThemeChoice::Dark));
    assert_eq!(app.new_background(), Some(light));
}
