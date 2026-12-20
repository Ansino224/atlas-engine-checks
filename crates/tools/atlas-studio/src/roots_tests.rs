//! The declaration roots of the Studio (UIA-1): a scroll, a drag of the gizmo and of a divider
//! declare only what they change, and whatever a person does, the interface declared part by
//! part is pixel by pixel the one declared whole in every frame.

use std::time::Duration;

use atlas_math::Vec3;
use atlas_platform::{ButtonState, Key as PKey, MouseButton, PlatformEvent};
use atlas_reflect::Value;
use atlas_ui::{UiNode, UiTree};

use crate::chrome::{FrameRate, BODY, DOCK};
use crate::commands;
use crate::look::HEADER;
use crate::panel::CONTENT;
use crate::panels::{console, files, hierarchy, inspector};
use crate::play::tests::{FakeLauncher, Shared as FakeState};
use crate::play::{Exit, PlayEvent};
use crate::project::{obj, text};
use crate::session::ThemeChoice;
use crate::strings::Lang;
use crate::studio_support::{declared_parts, key, Rig, CTRL, FRAME, SHIFT};
use crate::viewport::gizmo::Axis;
use crate::viewport::gizmo_panel_tests as gizmo;

fn to(x: f32, y: f32) -> PlatformEvent {
    PlatformEvent::MouseMove {
        x: f64::from(x),
        y: f64::from(y),
    }
}

fn button(button: MouseButton, down: bool) -> PlatformEvent {
    PlatformEvent::MouseButton {
        button,
        state: if down {
            ButtonState::Pressed
        } else {
            ButtonState::Released
        },
    }
}

/// A scene with more rows than the hierarchy shows.
fn tall() -> String {
    let rows: Vec<String> = (0..60)
        .map(|i| format!("    {{ id: \"ent_row{i:02}\", name: \"Row {i}\" }},\n"))
        .collect();
    format!(
        "//! atlas scene 1\n{{\n  entities: [\n{}  ],\n}}\n",
        rows.concat()
    )
}

#[test]
fn a_scroll_declares_only_the_scrolled_panel() {
    let mut r = Rig::with(
        "roots-scroll",
        &tall(),
        (1280, 720),
        Lang::En,
        ThemeChoice::Dark,
    );
    let (x, y) = r.centre(r.row("ent_row02"));
    r.events(&[to(x, y)]);
    r.settle();
    for _ in 0..4 {
        let wheel = PlatformEvent::Scroll { dx: 0.0, dy: -2.0 };
        let report = r.s.frame(&[wheel], FRAME);
        let parts = declared_parts(&r, &report);
        assert!(parts.contains(&(hierarchy::ID, CONTENT)), "{parts:?}");
        // What is under the still pointer moved: the view names it.
        for part in parts {
            assert!(
                part.0 == hierarchy::ID || part.0 == crate::viewport::panel::ID,
                "{part:?}"
            );
        }
    }
}

#[test]
fn a_gizmo_drag_declares_the_view_alone() {
    let mut r = gizmo::rig("roots-gizmo");
    let from = gizmo::on(&r, Axis::X, 0.7);
    let move_to = |dx: f64| gizmo::at(from.0 + dx, from.1);
    r.events(&[move_to(0.0), gizmo::mouse(true)]);
    r.events(&[move_to(8.0)]);
    r.settle();
    for i in 2..6 {
        let report = r.s.frame(&[move_to(8.0 * f64::from(i))], FRAME);
        let parts = declared_parts(&r, &report);
        assert_eq!(parts, [(crate::viewport::panel::ID, CONTENT)], "move {i}");
    }
    r.events(&[gizmo::mouse(false)]);
}

#[test]
fn a_divider_drag_declares_the_panels_it_resizes() {
    let mut r = Rig::new("roots-divider");
    let bar = r.s.node(&["studio", BODY, DOCK, "d0"]).unwrap();
    let (x, y) = r.centre(bar);
    r.events(&[to(x, y), button(MouseButton::Left, true)]);
    r.events(&[to(x + 8.0, y)]);
    r.settle();
    let width = |r: &Rig| {
        let slot = r.slot(hierarchy::ID).unwrap();
        r.tree().layout_rect(slot).unwrap().w
    };
    let before = width(&r);
    for i in 2..6_u8 {
        let report = r.s.frame(&[to(x + 8.0 * f32::from(i), y)], FRAME);
        let parts = declared_parts(&r, &report);
        assert!(parts.iter().all(|p| p.0 != "shell"), "move {i}: {parts:?}");
        // The tabs that fit follow the width of the frame before.
        let strip = parts.contains(&(hierarchy::ID, HEADER));
        assert_eq!(strip, i > 2, "move {i}: {parts:?}");
    }
    assert!(
        (width(&r) - before - 32.0).abs() < 1.0,
        "the panel follows the divider"
    );
    r.events(&[button(MouseButton::Left, false)]);
}

#[test]
fn orbit_declares_no_root() {
    let mut r = gizmo::rig("roots-orbit");
    let (x, y) = gizmo::screen(&r, Vec3::new(0.0, 3.0, 0.0));
    let alt = key(PKey::Alt, true);
    let (x, y) = (x as f32, y as f32);
    r.events(&[alt, to(x, y), button(MouseButton::Left, true)]);
    r.events(&[to(x + 6.0, y)]);
    r.settle();
    for i in 2..6_u8 {
        let report = r.s.frame(&[to(x + 6.0 * f32::from(i), y)], FRAME);
        assert_eq!(report.declared, 0, "move {i}: {:?}", report.parts);
        assert!(!report.damage.is_empty(), "move {i}: the axes turn");
    }
    r.events(&[button(MouseButton::Left, false), key(PKey::Alt, false)]);
}

#[test]
fn the_live_numbers_come_with_a_declaration_and_ask_for_none() {
    let mut r = Rig::new("roots-rate");
    let rate = |r: &mut Rig, fps: u32| {
        let rate = FrameRate { fps, ms: 1.0 };
        r.s.app_mut().set_frame_rate(rate);
    };
    rate(&mut r, 60);
    assert_eq!(r.s.frame(&[], FRAME).declared, 0, "a Studio at rest");
    let (x, y) = r.centre(r.row("ent_alpha"));
    let report = r.s.frame(&[to(x, y)], FRAME);
    let parts = declared_parts(&r, &report);
    assert!(parts.contains(&("shell", "status")), "{parts:?}");
}

#[test]
fn the_whole_settles_over_its_own_layout() {
    let mut r = Rig::new("roots-settle");
    // A change that no cell holds: the shell alone has to look at its layout once more.
    r.s.app_mut().shared_mut();
    for asks in [true, false] {
        assert!(r.s.frame(&[], FRAME).declared > 0);
        assert_eq!(r.studio().unsettled(), asks);
    }
}

/// The same numbers for a seed on every machine.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % (n.max(1) as u64)).unwrap()
    }

    fn pick<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.below(of.len())]
    }
}

/// The panels of the default layout.
const SHOWN: [&str; 5] = [
    hierarchy::ID,
    inspector::ID,
    files::ID,
    console::ID,
    crate::viewport::panel::ID,
];

/// Two Studios over the same project: one declares part by part, the other whole every frame.
struct Twins {
    parted: Rig,
    whole: Rig,
    fakes: [FakeState; 2],
    said: Vec<String>,
    frames: usize,
    by_parts: usize,
}

impl Twins {
    fn new(seed: u64) -> Self {
        let fakes = [FakeState::default(), FakeState::default()];
        let rig = |name: &str, fake: &FakeState| {
            let mut r = Rig::with(
                &format!("roots-{name}{seed}"),
                crate::viewport::bridge_tests::SCENE,
                (1280, 720),
                Lang::En,
                ThemeChoice::Dark,
            );
            let launcher = Box::new(FakeLauncher(fake.clone()));
            r.s.app_mut().set_launcher(launcher);
            r
        };
        let parted = rig("a", &fakes[0]);
        let mut whole = rig("b", &fakes[1]);
        whole.s.app_mut().declare_always();
        Self {
            parted,
            whole,
            fakes,
            said: Vec::new(),
            frames: 0,
            by_parts: 0,
        }
    }

    /// A frame of both with the same events, and the pixels compared.
    fn frame(&mut self, events: &[PlatformEvent], dt: Duration) {
        let report = self.parted.s.frame(events, dt);
        self.whole.s.frame(events, dt);
        self.frames += 1;
        // Parts, or the marks of the view drawn with no declaration at all (UIA-7).
        let drawn = report.declared == 0 && !report.damage.is_empty();
        self.by_parts += usize::from(!report.parts.is_empty() || drawn);
        let (a, b) = (
            self.parted.s.host().surface(),
            self.whole.s.host().surface(),
        );
        if (a.width, a.height) == (b.width, b.height) && a.data == b.data {
            return;
        }
        let at = a.data.iter().zip(&b.data).position(|(a, b)| a != b);
        let at = u32::try_from(at.unwrap_or(0) / 4).unwrap();
        let (x, y) = (at % a.width, at / a.width);
        let last = self.said.len().saturating_sub(12);
        panic!(
            "frame {} differs from the whole declaration first at {x},{y} ({}): {}; parts {:?}; after {:#?}",
            self.frames,
            self.named(x, y),
            self.apart(),
            report
                .parts
                .iter()
                .map(|(k, _)| self.parted.studio().panels().part_of(*k))
                .collect::<Vec<_>>(),
            &self.said[last..]
        );
    }

    /// The two focused nodes, and the first node that differs between the two trees.
    fn apart(&self) -> String {
        let trees = [self.parted.tree(), self.whole.tree()];
        let focus = [&self.parted, &self.whole].map(|r| r.s.host().router().focused());
        let focus = [0, 1].map(|i| focus[i].and_then(|k| trees[i].kind(trees[i].find(k)?)));
        let mut stack = vec![(trees.map(UiTree::root), String::new())];
        while let Some((pair, path)) = stack.pop() {
            let [Some(a), Some(b)] = pair else {
                return format!("focus {focus:?}, a node is in one tree only: {path}");
            };
            let seen = |tree: &UiTree, n: UiNode| {
                let rect = tree.scrolled_rect(n);
                let text = tree.text(n).map(str::to_owned);
                let shown = (tree.is_visible(n), tree.flags(n));
                format!("{rect:?} {text:?} {shown:?}")
            };
            let [was, is] = [seen(trees[0], a), seen(trees[1], b)];
            let path = format!("{path}/{:?}", trees[1].kind(b));
            if was != is {
                return format!("focus {focus:?}, {path}: {was} against {is}");
            }
            let mut below = [trees[0].children(a), trees[1].children(b)];
            loop {
                let next = [below[0].next(), below[1].next()];
                if next == [None, None] {
                    break;
                }
                stack.push((next, path.clone()));
            }
        }
        format!("the trees are the same, the focus {focus:?}")
    }

    /// The panel at a pixel.
    fn named(&self, x: u32, y: u32) -> String {
        let r = &self.parted;
        let (x, y) = (x as f32, y as f32);
        let here = SHOWN.into_iter().find(|id| {
            let rect = r.slot(id).and_then(|s| r.tree().layout_abs_rect(s));
            rect.is_some_and(|q| x >= q.x && y >= q.y && x < q.x + q.w && y < q.y + q.h)
        });
        here.unwrap_or("the chrome").to_owned()
    }

    /// A point of a random visible node of one panel, or of the whole window.
    fn somewhere(&self, rng: &mut Rng, panel: Option<&str>) -> (f32, f32) {
        let r = &self.parted;
        let root = panel.and_then(|id| r.slot(id)).or_else(|| r.tree().root());
        let mut all: Vec<UiNode> = Vec::new();
        let mut stack: Vec<UiNode> = root.into_iter().collect();
        while let Some(n) = stack.pop() {
            if r.tree().is_visible(n) != Some(true) {
                continue;
            }
            if r.tree()
                .scrolled_rect(n)
                .is_some_and(|q| q.w > 0.0 && q.h > 0.0)
            {
                all.push(n);
            }
            stack.extend(r.tree().children(n));
        }
        // A panel behind another tab shows nothing: the corner of the window then.
        if all.is_empty() {
            return (2.0, 2.0);
        }
        r.centre(all[rng.below(all.len())])
    }

    fn command(&mut self, id: &str, args: &Value) {
        for r in [&mut self.parted, &mut self.whole] {
            let _ = r.s.app_mut().shared_mut().run(id, args.clone());
        }
    }

    fn press(&mut self, k: PKey, held: &[PKey]) {
        let mut ev: Vec<PlatformEvent> = held.iter().map(|m| key(*m, true)).collect();
        ev.extend([key(k, true), key(k, false)]);
        ev.extend(held.iter().map(|m| key(*m, false)));
        self.frame(&ev, FRAME);
    }

    /// A run starts, says something, stops or crashes.
    fn run(&mut self, rng: &mut Rng) {
        let live = self.parted.studio().shared().play.state().is_live();
        if !live {
            for r in [&mut self.parted, &mut self.whole] {
                r.s.app_mut().play_control(PlayEvent::Play);
            }
            return;
        }
        let how = rng.below(4);
        for fake in &self.fakes {
            let mut f = fake.borrow_mut();
            match how {
                0 => f.exit = Some(Exit::Code(i32::from(rng.0.is_multiple_of(2)))),
                1 => f.pending.push("warning[game.ai]: a line of the run".into()),
                2 => f
                    .pending
                    .push("atlas run: started fixture scene scenes/main.atl entities 4".into()),
                _ => f.stops_on_close = true,
            }
        }
        if how == 3 {
            for r in [&mut self.parted, &mut self.whole] {
                r.s.app_mut().play_control(PlayEvent::Stop);
            }
        }
    }

    /// One thing a person does, over some frames.
    fn step(&mut self, rng: &mut Rng) {
        let panel = rng.pick(&[Some(0), Some(0), Some(1), Some(2), Some(3), Some(4), None]);
        let panel = panel.map(|i| SHOWN[i]);
        let (x, y) = self.somewhere(rng, panel);
        let what = rng.below(22);
        self.said
            .push(format!("{what} in {panel:?} at {x:.1},{y:.1}"));
        match what {
            0..=13 => self.point(what, (x, y), rng),
            14..=16 => self.keys(what, rng),
            _ => self.shell(what, rng),
        }
        for _ in 0..rng.below(4) {
            self.frame(&[], FRAME);
        }
    }

    /// The pointer at a place: moves, wheels, clicks and drags.
    fn point(&mut self, what: usize, (x, y): (f32, f32), rng: &mut Rng) {
        match what {
            0..=4 => {
                for i in 0..3_u8 {
                    self.frame(&[to(x + f32::from(i), y + f32::from(i))], FRAME);
                }
            }
            5 | 6 => {
                let dy = rng.pick(&[-3.0, -1.0, 1.0, 2.0]);
                self.frame(&[to(x, y)], FRAME);
                for _ in 0..2 {
                    self.frame(&[PlatformEvent::Scroll { dx: 0.0, dy }], FRAME);
                }
            }
            7 | 8 => {
                let held = rng.pick(&[None, Some(CTRL), Some(SHIFT)]);
                let mut ev = vec![to(x, y)];
                ev.extend(held.map(|k| key(k, true)));
                ev.extend([
                    button(MouseButton::Left, true),
                    button(MouseButton::Left, false),
                ]);
                ev.extend(held.map(|k| key(k, false)));
                self.frame(&ev, FRAME);
            }
            // A drag of whatever is there: a row, a tab, a divider, a handle, a box in the view.
            9..=12 => {
                let end = self.somewhere(rng, None);
                let which = if what == 12 {
                    MouseButton::Right
                } else {
                    MouseButton::Left
                };
                self.frame(&[to(x, y), button(which, true)], FRAME);
                for i in 1..=4_u8 {
                    let f = f32::from(i) / 4.0;
                    let at = to(x + (end.0 - x) * f, y + (end.1 - y) * f);
                    let turn = PlatformEvent::MouseDelta { dx: 3.0, dy: 1.0 };
                    self.frame(&[at, turn], FRAME);
                }
                self.frame(&[], Duration::from_millis(400));
                self.frame(&[button(which, false)], FRAME);
            }
            _ => {
                self.frame(&[to(x, y)], FRAME);
                let right = [
                    button(MouseButton::Right, true),
                    button(MouseButton::Right, false),
                ];
                self.frame(&right, FRAME);
            }
        }
    }

    /// Keys, text, and text in the filter of the hierarchy.
    fn keys(&mut self, what: usize, rng: &mut Rng) {
        match what {
            14 => {
                let (k, held): (PKey, &[PKey]) = rng.pick(&[
                    (PKey::Char('Z'), &[CTRL] as &[PKey]),
                    (PKey::Char('Y'), &[CTRL]),
                    (PKey::Char('D'), &[CTRL]),
                    (PKey::Char('G'), &[CTRL]),
                    (PKey::Delete, &[]),
                    (PKey::Down, &[]),
                    (PKey::Right, &[]),
                    (PKey::Tab, &[]),
                    (PKey::Escape, &[]),
                    (PKey::Enter, &[]),
                    (PKey::Char('W'), &[]),
                    (PKey::Char('R'), &[]),
                    (PKey::F(2), &[]),
                ]);
                self.said.push(format!("key {k:?} {held:?}"));
                self.press(k, held);
            }
            15 => {
                let t = rng.pick(&["a", "1", "Ball", " "]);
                self.frame(&[PlatformEvent::Text(t.to_owned())], FRAME);
            }
            _ => {
                let filter = (self.parted.panel(hierarchy::ID))
                    .and_then(|h| self.parted.under(h, &["search", hierarchy::FILTER]));
                if let Some(node) = filter {
                    let (x, y) = self.parted.centre(node);
                    let press = [
                        to(x, y),
                        button(MouseButton::Left, true),
                        button(MouseButton::Left, false),
                    ];
                    self.frame(&press, FRAME);
                    self.frame(&[PlatformEvent::Text("r".to_owned())], FRAME);
                }
            }
        }
    }

    /// What reaches the shell: the layout, the look, the size, a run, time.
    fn shell(&mut self, what: usize, rng: &mut Rng) {
        match what {
            17 => {
                let id = rng.pick(&SHOWN);
                let id = rng.pick(&[
                    (commands::TOGGLE_PANEL, id),
                    (commands::PANEL_ACTIVATE, id),
                    (commands::PANEL_MAXIMISE, id),
                    (commands::LAYOUT_RESET, id),
                ]);
                self.said.push(format!("{id:?}"));
                self.command(id.0, &obj(&[("panel", text(id.1))]));
            }
            18 => {
                let id = rng.pick(&[
                    commands::THEME,
                    commands::LANG,
                    commands::ACCENT,
                    commands::PALETTE,
                    commands::MENUS_CLOSE,
                    commands::LAYOUT_MENU,
                    crate::viewport::pivot::EDIT,
                ]);
                self.said.push(id.to_owned());
                self.command(id, &obj(&[]));
            }
            19 => {
                let (width, height) = rng.pick(&[(1280, 720), (1100, 640), (1281, 719)]);
                self.frame(&[PlatformEvent::Resized { width, height }], FRAME);
            }
            20 => self.run(rng),
            _ => self.frame(&[], Duration::from_millis(rng.pick(&[16, 600, 1500]))),
        }
    }
}

fn parted_equals_whole(seed: u64) {
    let mut twins = Twins::new(seed);
    let mut rng = Rng(seed);
    for _ in 0..70 {
        twins.step(&mut rng);
    }
    let fault = twins.parted.studio().fault();
    assert!(fault.is_none(), "{fault:?}");
    assert!(
        twins.by_parts > twins.frames / 10,
        "{} of {} frames changed by parts",
        twins.by_parts,
        twins.frames
    );
}

#[test]
fn studio_by_parts_equals_studio_whole_seed_1() {
    parted_equals_whole(1);
}

#[test]
fn studio_by_parts_equals_studio_whole_seed_2() {
    parted_equals_whole(2);
}

#[test]
fn studio_by_parts_equals_studio_whole_seed_3() {
    parted_equals_whole(3);
}

#[test]
fn studio_by_parts_equals_studio_whole_seed_4() {
    parted_equals_whole(4);
}
