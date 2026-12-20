//! The host's paint threads: started by the first large paint, kept, and never seen in a pixel.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use atlas_text::test_font::TestFontSpec;
use atlas_text::{FontSystem, TextStyle};
use atlas_ui::layout::PhysRect;
use atlas_ui::paint::{Band, BandRunner, DrawCmd, DrawList, Fill, SoftPainter, Surface, UiPainter};
use atlas_ui::{Action, Decl, NodeKind};
use atlas_ui_style::{Rgba, Theme};
use atlas_ui_text::TextBridge;

use crate::threads::PaintThreads;
use crate::{FrameReport, HostConfig, Ui, UiApp, UiHost, View};

const SIZE: (u32, u32) = (1280, 720);

struct Shared(Rc<PaintThreads>, Rc<RefCell<Vec<usize>>>);

impl BandRunner for Shared {
    fn threads(&self) -> usize {
        self.0.threads()
    }

    fn run(&self, bands: &mut [Band<'_>]) {
        self.1.borrow_mut().push(bands.len());
        self.0.run(bands);
        assert!(bands.iter().all(Band::is_painted), "all done on return");
    }
}

fn rows() -> DrawList {
    let mut list = DrawList::new();
    for y in 0..72 {
        list.push(DrawCmd::Rect {
            rect: PhysRect {
                x: y,
                y: y * 10,
                w: 1200,
                h: 14,
            },
            radii: [4; 4],
            fill: Fill::Solid(Rgba {
                r: (y * 3) as u8,
                g: 200,
                b: 90,
                a: 130,
            }),
        });
    }
    list
}

#[test]
fn the_threads_start_with_the_first_large_paint_and_are_kept() {
    let threads = Rc::new(PaintThreads::new(4));
    let bands = Rc::new(RefCell::new(Vec::new()));
    let mut p = SoftPainter::new().with_bands(Box::new(Shared(threads.clone(), bands.clone())));
    let mut s = Surface::new(SIZE.0, SIZE.1, 1.0);
    let small = PhysRect {
        x: 3,
        y: 5,
        w: 200,
        h: 30,
    };
    p.paint(&rows(), &mut s, &[small]);
    assert!(!threads.started(), "a small change starts no thread");
    let all = s.bounds();
    p.paint(&rows(), &mut s, &[all]);
    assert!(threads.started());
    p.paint(&rows(), &mut s, &[all]);
    assert_eq!(bands.borrow().len(), 2, "only the large paints are split");
    let mut one = Surface::new(SIZE.0, SIZE.1, 1.0);
    SoftPainter::new().paint(&rows(), &mut one, &[all]);
    assert!(s == one, "the pixels differ");
}

/// Forty labels that change every frame, one under the other.
struct Labels(u32);

impl UiApp for Labels {
    fn declare(&mut self, _view: &View<'_>) -> Decl {
        self.0 += 1;
        Decl::named("root", NodeKind::Panel).children((0..40).map(|i| {
            Decl::named(&format!("l{i}"), NodeKind::Label).text(format!("value {}", self.0 + i))
        }))
    }

    fn on_action(&mut self, _ui: &mut Ui<'_>, _action: &Action) {}
}

#[test]
fn a_host_draws_the_same_on_one_thread_and_on_four() {
    let frames = |threads: usize| -> (Vec<u8>, Vec<FrameReport>) {
        let mut fonts = FontSystem::new();
        fonts
            .add_font_bytes(TestFontSpec::default().build(), "CC0-1.0")
            .unwrap();
        let text = TextBridge::new(fonts, TextStyle::new(&["Atlas Test"], 10.0));
        let config = HostConfig {
            size: SIZE,
            scale: 1.0,
            theme: Theme::dark(),
            pad_text: true,
        };
        let mut host = UiHost::new(text, &config);
        host.set_paint_threads(threads);
        let mut app = Labels(0);
        let reports = (0..3).map(|_| host.frame(&mut app, &[], Duration::ZERO));
        let reports = reports.collect();
        (host.surface().data.clone(), reports)
    };
    let (one, reports) = frames(1);
    let (four, split) = frames(4);
    assert!(one == four, "the pixels differ");
    for (a, b) in reports.iter().zip(&split) {
        assert_eq!((&a.error, &a.damage, a.paint), (&None, &b.damage, b.paint));
    }
    assert!(reports[2].paint.pixels_written > 0, "the labels changed");
}
