//! What a host keeps between frames never shows: after any change the picture is the one a new
//! host draws, and the kept texts stay bounded.

use std::time::Duration;

use atlas_text::test_font::TestFontSpec;
use atlas_text::{FontSystem, TextStyle};
use atlas_ui::layout::{Anchor, LayoutStyle, Len, Position};
use atlas_ui::{Action, Decl, LocalKey, NodeKind, StyleOverrides, WidgetKey};
use atlas_ui_style::{Rgba, Theme};
use atlas_ui_text::{TextBridge, RUN_TEXTS};

use crate::{FrameReport, HostConfig, Ui, UiApp, UiHost, View};

const SEEDS: u64 = 30; // tunable: random interfaces per run
const STEPS: u64 = 12; // fixed: changes of one interface, each checked against a new host

/// `SplitMix64`: the tests' own generator.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        (z ^ (z >> 31)) % n
    }
}

/// The same words in two languages.
const WORDS: [[&str; 4]; 2] = [
    ["Health 10", "Ammo", "a long line that wraps", "7"],
    [
        "Vida 10",
        "Balas",
        "una linea larga que se parte en dos",
        "7",
    ],
];

#[derive(Clone)]
struct Label {
    word: usize,
    size: Option<u8>,
    tone: u8,
}

#[derive(Clone)]
struct Panel {
    id: u64,
    labels: Vec<Label>,
    wide: f32,
    part: f32,
    end: bool,
    shown: bool,
}

/// A HUD of anchored panels; a second one sits at a part of the first, whose size it follows.
#[derive(Clone)]
struct Hud {
    panels: Vec<Panel>,
    next: u64,
    language: usize,
    scale: f64,
    dark: bool,
}

impl Hud {
    fn new(rng: &mut Rng) -> Self {
        let mut hud = Self {
            panels: Vec::new(),
            next: 0,
            language: 0,
            scale: 1.0,
            dark: true,
        };
        for _ in 0..2 + rng.below(3) {
            hud.add(rng);
        }
        hud
    }

    fn label(rng: &mut Rng) -> Label {
        Label {
            word: rng.below(4) as usize,
            size: (rng.below(3) == 0).then(|| 8 + rng.below(8) as u8),
            tone: rng.below(3) as u8,
        }
    }

    fn add(&mut self, rng: &mut Rng) {
        self.panels.push(Panel {
            id: self.next,
            labels: (0..=rng.below(3)).map(|_| Self::label(rng)).collect(),
            wide: 40.0 + rng.below(60) as f32,
            part: rng.below(5) as f32 / 4.0,
            end: rng.below(2) == 0,
            shown: true,
        });
        self.next += 1;
    }

    fn change(&mut self, rng: &mut Rng) {
        let at = rng.below(self.panels.len() as u64) as usize;
        match rng.below(10) {
            0..=3 => {
                let n = self.panels[at].labels.len() as u64;
                self.panels[at].labels[rng.below(n) as usize] = Self::label(rng);
            }
            4 => self.language = 1 - self.language,
            5 => self.scale = [1.0, 1.25, 1.5, 2.0][rng.below(4) as usize],
            6 => self.dark = !self.dark,
            7 => self.add(rng),
            8 if self.panels.len() > 1 => {
                self.panels.remove(at);
            }
            8 => {}
            _ => {
                let panel = &mut self.panels[at];
                match rng.below(3) {
                    0 => panel.shown = !panel.shown,
                    1 => panel.part = rng.below(5) as f32 / 4.0,
                    _ => panel.wide = 40.0 + rng.below(60) as f32,
                }
            }
        }
    }

    fn draw(&mut self, host: &mut UiHost) -> FrameReport {
        host.set_scale(self.scale);
        host.set_theme(if self.dark {
            Theme::dark()
        } else {
            Theme::light()
        });
        host.frame(self, &[], Duration::ZERO)
    }
}

impl UiApp for Hud {
    fn declare(&mut self, _view: &View<'_>) -> Decl {
        Decl::named("root", NodeKind::Panel).children(self.panels.iter().map(|p| {
            let labels = p.labels.iter().enumerate().map(|(i, l)| {
                let o = StyleOverrides {
                    fg: Some(Rgba::rgb(90 * l.tone, 200, 120)),
                    font_size: l.size,
                    ..StyleOverrides::NONE
                };
                Decl::new(LocalKey::from_id(i as u64), NodeKind::Label)
                    .text(WORDS[self.language][l.word])
                    .overrides(o)
            });
            Decl::new(LocalKey::from_id(p.id), NodeKind::Panel)
                .children(labels)
                .child(Decl::named("bar", NodeKind::Panel))
        }))
    }

    fn configure(&mut self, ui: &mut Ui<'_>) {
        let root = WidgetKey::root(LocalKey::named("root"), NodeKind::Panel);
        for p in &self.panels {
            let key = root.child(LocalKey::from_id(p.id), NodeKind::Panel);
            let node = ui.tree.find(key).unwrap();
            let mut style = LayoutStyle::column().sized(Len::Px(p.wide), Len::Auto);
            let (at, off) = (Len::Pct(p.part), Len::Px(4.0));
            style.position = Position::Anchor(if p.end {
                Anchor::corner(off, at)
            } else {
                Anchor::at(at, off).pivot(p.part, 0.0)
            });
            ui.tree.set_layout_style(node, style).unwrap();
            ui.tree.set_visible(node, p.shown).unwrap();
            let bar = ui
                .tree
                .find(key.child(LocalKey::named("bar"), NodeKind::Panel))
                .unwrap();
            let style = LayoutStyle::row().sized(Len::Pct(p.part), Len::Px(3.0));
            ui.tree.set_layout_style(bar, style).unwrap();
        }
    }

    fn on_action(&mut self, _ui: &mut Ui<'_>, _action: &Action) {}
}

fn bridge() -> TextBridge {
    let mut fonts = FontSystem::new();
    fonts
        .add_font_bytes(TestFontSpec::default().build(), "CC0-1.0")
        .unwrap();
    TextBridge::new(fonts, TextStyle::new(&["Atlas Test"], 10.0))
}

fn host(text: &TextBridge) -> UiHost {
    let config = HostConfig {
        size: (220, 160),
        scale: 1.0,
        theme: Theme::dark(),
        pad_text: true,
    };
    UiHost::new(text.clone(), &config)
}

#[test]
fn a_kept_host_draws_what_a_new_one_draws() {
    for seed in 0..SEEDS {
        let mut rng = Rng(seed);
        let mut hud = Hud::new(&mut rng);
        let mut kept = host(&bridge());
        hud.draw(&mut kept);
        for step in 0..STEPS {
            for _ in 0..=rng.below(2) {
                hud.change(&mut rng);
            }
            let report = hud.draw(&mut kept);
            assert_eq!(report.error, None);
            let mut new = host(&bridge());
            hud.draw(&mut new);
            assert!(
                kept.surface() == new.surface(),
                "seed {seed}, step {step}: an old value is drawn"
            );
        }
    }
}

/// One label that shows another text every frame, and one that never changes.
struct Clock(usize);

impl UiApp for Clock {
    fn declare(&mut self, _view: &View<'_>) -> Decl {
        Decl::named("root", NodeKind::Panel)
            .child(Decl::named("title", NodeKind::Label).text("title"))
            .child(Decl::named("clock", NodeKind::Label).text(format!("t {}", self.0)))
    }

    fn on_action(&mut self, _ui: &mut Ui<'_>, _action: &Action) {}
}

#[test]
fn a_text_that_changes_every_frame_does_not_grow_the_kept_runs() {
    let text = bridge();
    let mut host = host(&text);
    let frames = 4 * RUN_TEXTS;
    for frame in 0..frames {
        host.frame(&mut Clock(frame), &[], Duration::ZERO);
    }
    assert!(text.run_count() <= 3 * RUN_TEXTS, "{}", text.run_count());
    // The title, drawn once in the first frame, is still there for a repaint of everything.
    host.set_theme(Theme::light());
    host.frame(&mut Clock(frames), &[], Duration::ZERO);
    let mut new = self::host(&bridge());
    new.set_theme(Theme::light());
    new.frame(&mut Clock(frames), &[], Duration::ZERO);
    let same = host.surface() == new.surface();
    assert!(same, "the title is missing");
}
