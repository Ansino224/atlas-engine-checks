//! A drag of a divider beside the 3D view (L-studio-126): the last picture is stretched while the
//! drag lasts, so nothing the size of the view is made again, and the view is drawn at its final
//! size when the drag ends, however it ends. GPU tests skip with a message when there is no
//! adapter.

use atlas_platform::{ButtonState, Key as PKey, MouseButton, PlatformEvent};
use atlas_rhi::Gpu;

use super::render::{render_offscreen, ViewportRenderer};
use crate::chrome::{BODY, DOCK};
use crate::commands::{toggle_of, LAYOUT_RESET, PROJECT_CLOSE};
use crate::docking_tests::grip;
use crate::panels::inspector;
use crate::project::obj;
use crate::studio_support::{Rig, FRAME};

fn gpu() -> Option<Gpu> {
    let gpu = Gpu::shared_headless();
    gpu.map_err(|e| eprintln!("skipping GPU test: {e}")).ok()
}

fn to((x, y): (f32, f32)) -> PlatformEvent {
    PlatformEvent::MouseMove {
        x: f64::from(x),
        y: f64::from(y),
    }
}

fn left(state: ButtonState) -> PlatformEvent {
    PlatformEvent::MouseButton {
        button: MouseButton::Left,
        state,
    }
}

/// A Studio and the renderer of its view, as the window has them.
struct Bench {
    r: Rig,
    gpu: Gpu,
    renderer: ViewportRenderer,
}

impl Bench {
    /// A Studio whose view was drawn once.
    fn new(test: &str) -> Option<Self> {
        let gpu = gpu()?;
        let renderer = ViewportRenderer::new(&gpu).unwrap();
        let r = Rig::new(test);
        let mut b = Self { r, gpu, renderer };
        assert!(b.draw());
        Some(b)
    }

    /// The size of the view on the screen; none while it does not show.
    fn shown(&self) -> Option<(u32, u32)> {
        let rect = self.r.studio().viewport_rect(self.r.tree())?;
        Some((rect.w.try_into().unwrap(), rect.h.try_into().unwrap()))
    }

    /// Draws the view as the window does after each frame; whether it drew.
    fn draw(&mut self) -> bool {
        let Some(size) = self.shown() else {
            return false;
        };
        let view = &self.r.studio().shared().view;
        self.renderer.draw(&self.gpu, view, size).unwrap()
    }

    /// The size of the picture.
    fn picture(&self) -> (u32, u32) {
        let t = self.renderer.texture().unwrap();
        (t.width(), t.height())
    }

    fn frame(&mut self, events: &[PlatformEvent]) -> bool {
        self.r.s.frame(events, FRAME);
        self.draw()
    }

    /// Takes the divider left of the Inspector; where it is.
    fn take(&mut self) -> (f32, f32) {
        let divider = self.r.s.node(&["studio", BODY, DOCK, "d1"]).unwrap();
        let at = self.r.centre(divider);
        self.frame(&[to(at), left(ButtonState::Pressed)]);
        at
    }

    /// Runs a command of the Studio and draws what it leaves.
    fn run(&mut self, command: &str) {
        let shared = self.r.s.app_mut().shared_mut();
        shared.run(command, obj(&[])).unwrap();
        self.frame(&[]);
    }
}

#[test]
fn a_divider_drag_keeps_the_view_targets() {
    let Some(mut b) = Bench::new("resize-drag") else {
        return;
    };
    let (x, y) = b.take();
    let (size, passes) = (b.picture(), b.renderer.passes());
    for step in 1..=30_u8 {
        b.frame(&[to((x - 3.0 * f32::from(step), y))]);
        assert_eq!(b.picture(), size, "step {step}: the same target");
        assert_eq!(b.renderer.passes(), passes, "step {step}: no pass");
    }
    assert_ne!(b.shown(), Some(size), "the view did change its size");
    // What changes in the scene still shows, in the same target.
    b.r.s.app_mut().shared_mut().view.touch();
    assert!(b.draw());
    assert_eq!(b.picture(), size);
    // A picture stretched by more than a quarter is made again.
    b.frame(&[to((x - 400.0, y))]);
    assert_eq!(Some(b.picture()), b.shown());
}

#[test]
fn the_view_is_drawn_at_its_final_size_when_the_drag_ends() {
    let Some(mut b) = Bench::new("resize-end") else {
        return;
    };
    let (x, y) = b.take();
    b.frame(&[to((x - 60.0, y))]);
    assert_ne!(Some(b.picture()), b.shown(), "stretched during the drag");
    assert!(b.frame(&[left(ButtonState::Released)]));
    assert_eq!(Some(b.picture()), b.shown());
    // The picture at rest is the one a view that never was dragged has.
    let view = &b.r.studio().shared().view;
    let fresh = render_offscreen(&b.gpu, view, b.picture()).unwrap();
    assert!(b.renderer.read(&b.gpu).unwrap() == fresh, "the same pixels");
    // Dragged back to where it was, nothing is left to draw.
    let (x, y) = b.take();
    b.frame(&[to((x - 40.0, y))]);
    b.frame(&[to((x, y))]);
    assert!(!b.frame(&[left(ButtonState::Released)]));
    assert_eq!(Some(b.picture()), b.shown());
}

#[test]
fn the_drag_of_a_panel_stretches_no_view() {
    let Some(mut b) = Bench::new("resize-panel") else {
        return;
    };
    let (x, y) = grip(&b.r, inspector::ID);
    b.frame(&[to((x, y)), left(ButtonState::Pressed)]);
    b.frame(&[to((x - 60.0, y + 40.0))]);
    b.frame(&[to((x - 90.0, y + 60.0))]);
    assert!(
        b.r.studio().panels().dragged().is_some(),
        "a panel is dragged"
    );
    assert!(!b.r.studio().shared().view.stretches());
}

/// A way a drag ends before its release over the divider.
type CutShort = (&'static str, fn(&mut Bench));

#[test]
fn a_drag_cut_short_leaves_no_stretched_view() {
    let ways: [CutShort; 6] = [
        ("escape", |b| {
            let pressed = PlatformEvent::Key {
                key: PKey::Escape,
                state: ButtonState::Pressed,
                repeat: false,
            };
            b.frame(&[pressed]);
        }),
        ("the window loses the focus", |b| {
            b.frame(&[PlatformEvent::FocusLost]);
        }),
        ("released outside the window", |b| {
            b.frame(&[to((-50.0, -50.0)), left(ButtonState::Released)]);
        }),
        ("the panel beside it closes", |b| {
            b.run(&toggle_of(inspector::ID));
        }),
        ("the layout is reset", |b| b.run(LAYOUT_RESET)),
        ("the project closes", |b| b.run(PROJECT_CLOSE)),
    ];
    for (i, (way, cut)) in ways.into_iter().enumerate() {
        let Some(mut b) = Bench::new(&format!("resize-cut-{i}")) else {
            return;
        };
        let (x, y) = b.take();
        b.frame(&[to((x - 60.0, y))]);
        assert_ne!(Some(b.picture()), b.shown(), "{way}: not dragged");
        cut(&mut b);
        b.frame(&[]);
        b.frame(&[to((x - 62.0, y))]);
        // Before the release; after a reset the pointer still holds the same divider.
        let held = b.r.studio().shared().view.stretches();
        assert_eq!(held, way == "the layout is reset", "{way}");
        b.frame(&[left(ButtonState::Released)]);
        b.frame(&[]);
        if let Some(shown) = b.shown() {
            assert_eq!(b.picture(), shown, "{way}");
        } else {
            assert_eq!(way, "the project closes");
        }
        let held = b.r.studio().shared().view.stretches();
        assert!(!held, "{way}: the next view would stretch");
    }
}
