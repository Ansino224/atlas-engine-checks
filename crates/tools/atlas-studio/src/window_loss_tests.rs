//! The Studio's window whose surface or device is lost (runtime robustness RR-4): the viewport
//! comes back and the unsaved work stays; a Studio that cannot draw any more ends, and the next
//! one offers the work. The window is `atlas_rhi::TestWindow`, on software devices of the test's
//! own, because a loss ends one.

use atlas_platform::{FrameDriver, Key, WindowApp};
use atlas_rhi::{Gpu, SurfaceFault, TestWindow};

use super::tests::{step, windowless};
use super::StudioWindow;
use crate::session::{Session, ThemeChoice};
use crate::strings::Lang;
use crate::studio_support::{components, options, Folder, Rig, FRAME};

const SIZE: (u32, u32) = (1280, 720);

/// The Studio with an entity deleted and not saved.
struct Work {
    app: StudioWindow,
    driver: FrameDriver,
    window: TestWindow,
    /// The scene with the change.
    text: String,
    dir: Folder,
}

impl Work {
    /// `None` with a message on a machine without the software adapter.
    fn new(test: &str) -> Option<Self> {
        let mut r = Rig::new(test);
        r.click_row("ent_gamma", &[]);
        r.key(Key::Delete, &[]);
        r.settle();
        let text = r.scene_text();
        let Rig { s, dir } = r;
        let (mut app, window) = (windowless(s), TestWindow::new());
        let opened = window.clone();
        app.start_graphics(Box::new(move |_| {
            Ok((Gpu::headless_software()?, opened.surface(SIZE)))
        }));
        if let Some(e) = app.failure.borrow().as_ref() {
            assert!(e.contains("ATL-RHI-0001"), "{e}");
            eprintln!("skipping GPU test: {e}");
            return None;
        }
        let mut work = Self {
            app,
            driver: FrameDriver::new(SIZE, 1.0),
            window,
            text,
            dir,
        };
        work.frames(10);
        Some(work)
    }

    fn frames(&mut self, n: usize) {
        step(&mut self.app, &mut self.driver, &[], n);
        assert!(self.app.failure.borrow().is_none());
    }

    fn gpu(&self) -> &Gpu {
        &self.app.gfx.as_ref().unwrap().gpu
    }

    /// The pixels of the viewport in the window (the rest shows the frame rate, which moves).
    fn viewport(&self) -> Vec<u8> {
        let session = &self.app.session;
        let r = session.app().viewport_rect(session.host().tree()).unwrap();
        let pixels = self.window.picture(self.gpu()).unwrap();
        let wide = SIZE.0 as usize * 4;
        let (left, width) = (r.x as usize * 4, r.w as usize * 4);
        let rows = pixels.chunks(wide).skip(r.y as usize).take(r.h as usize);
        rows.flat_map(|row| row[left..left + width].to_vec())
            .collect()
    }

    /// The work is there, unsaved.
    fn kept(&self) {
        let project = self.app.session.app().shared().project.as_ref().unwrap();
        let scene = project.scene().unwrap();
        assert_eq!(scene.text(), self.text);
        assert!(scene.is_dirty());
    }

    fn codes(&self) -> Vec<&str> {
        let kept = self.app.session.app().shared().diagnostics.iter();
        kept.map(|d| d.code.as_str()).collect()
    }
}

#[test]
fn a_lost_surface_keeps_the_viewport_and_the_unsaved_work() {
    let Some(mut work) = Work::new("loss-surface") else {
        return;
    };
    let before = work.viewport();
    assert!(before.chunks(4).any(|p| p != &before[..4]), "it is drawn");
    for fault in [
        SurfaceFault::Lost,
        SurfaceFault::Refused,
        SurfaceFault::Timeout,
    ] {
        work.window.fault(fault);
        work.app.redraw = true;
        work.frames(3);
        assert!(work.viewport() == before, "{fault:?}");
        work.kept();
    }
    assert_eq!(work.codes(), Vec::<&str>::new());
    assert_eq!((work.window.made(), work.window.most_alive()), (3, 1));
}

#[test]
fn a_lost_device_keeps_the_viewport_and_the_unsaved_work() {
    let Some(mut work) = Work::new("loss-device") else {
        return;
    };
    let before = work.viewport();
    work.gpu().inject_loss().unwrap();
    work.frames(5);
    assert!(work.viewport() == before, "the same picture");
    work.kept();
    assert_eq!(work.codes(), ["ATL-RHI-0010"], "one line says it");
}

#[test]
fn a_studio_that_cannot_draw_any_more_ends_and_the_work_is_offered() {
    let Some(mut work) = Work::new("loss-for-good") else {
        return;
    };
    work.window.always(Some(SurfaceFault::Lost));
    work.app.redraw = true;
    for _ in 0..100 {
        step(&mut work.app, &mut work.driver, &[], 1);
        if work.app.failure.borrow().is_some() {
            break;
        }
    }
    let failure = work.app.failure.borrow().clone();
    assert!(
        failure.as_ref().is_some_and(|e| e.contains("ATL-RHI-0010")),
        "{failure:?}"
    );
    let Work { app, dir, text, .. } = work;
    drop(app);
    let mut again = Session::studio(
        crate::tests::bridge(),
        &options(SIZE, Lang::En, ThemeChoice::Dark),
    );
    again.app_mut().set_components(components());
    again.app_mut().open(dir.path()).unwrap();
    again.frame(&[], FRAME);
    assert!(again.app().shared().recovery.is_some(), "it is offered");
    again.app_mut().recover_for_tests();
    let saved = std::fs::read_to_string(dir.path().join("scenes/main.atl")).unwrap();
    assert_eq!(saved, text);
}

#[test]
fn a_studio_with_no_graphics_ends_with_the_reason() {
    let mut app = windowless(Rig::new("loss-start").s);
    app.start_graphics(Box::new(|_| {
        Err(atlas_core::err!(
            atlas_rhi::errors::NO_ADAPTER,
            reason = "none"
        ))
    }));
    let mut driver = FrameDriver::new(SIZE, 1.0);
    let flow = driver.step(&mut app, FRAME);
    assert_eq!(flow, atlas_platform::Flow::Exit);
    let _ = app.next_frame();
    let failure = app.failure.borrow().clone();
    assert!(failure.is_some_and(|e| e.contains("ATL-RHI-0001")));
}
