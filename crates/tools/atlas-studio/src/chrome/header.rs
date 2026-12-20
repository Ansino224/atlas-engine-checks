//! The title bar of the approved canvas (studio-ux-v2 section 6, row 1): the product and the
//! menus at the left (the open scene is the viewport's tab, row 5), the workspace switcher in the centre, the play group and the
//! layout button at the right, 44 px high over the top of the window.

use atlas_ui::input::HitMode;
use atlas_ui::layout::{Align, Container, Edges, Justify, LayoutStyle, Len, Position};
use atlas_ui::widgets::{
    menu, with_tooltip, Access, ButtonStyle, MenuEntry, MenuItemSpec, Metrics, Role, Widget,
};
use atlas_ui::{Decl, NodeKind, NodeProps};
use atlas_ui_style::{ColorRole, Component, StudioIcon, Theme};

use super::fold::{fold, Part, Ruler, Step};
use super::{menu_lists, menus, Menus, CHIP, HEADER, LAYOUT, RUN_BAR};
use crate::commands::{
    LAYOUT_MENU, LAYOUT_SAVE, PAUSE, PLAY, PLAY_MODE, PLAY_RESTART, PLAY_TARGET, STOP,
};
use crate::layouts::Preset;
use crate::look::{
    bar_button, bar_group, icon_in, spacer, GROUP_BUTTON_H, ICON_LIST, PLAY_W, TITLE_BAR_H,
};
use crate::panel::Shared;
use crate::play::{PlayMode, PlayState};
use crate::project::{obj, text};

/// The name of the workspace switcher in the title bar.
pub const WORKSPACES: &str = "workspaces";
/// The name of the engine's mark (and the Hub's name) at the left of the title bar.
pub const BRAND: &str = "brand";
/// The name beside the mark in the Hub's header (hub.md 4.1); the Studio's bar shows the mark
/// alone (the interface rule).
const HUB_NAME: &str = "Atlas"; // fixed: the engine's name

/// The name of the run target's button in the play group.
pub const TARGET: &str = "target";
/// The name of the menu under it.
pub const TARGET_MENU: &str = "targetmenu";

/// The workspaces of the switcher, the one list of studio-ux-v2 section 6.1: name, title key and
/// icon. Scene, Script and Animation are layout presets (CU-1); the others have no panels yet.
const WORKSPACE_LIST: [(&str, &str, StudioIcon); 5] = [
    ("ws_scene", "workspace.scene", StudioIcon::Entity),
    ("ws_script", "workspace.script", StudioIcon::Script),
    ("ws_interface", "workspace.interface", StudioIcon::Interface),
    ("ws_animation", "workspace.animation", StudioIcon::Animation),
    ("ws_audio", "workspace.audio", StudioIcon::Audio),
]; // fixed: the one workspace list (owner decision 2026-12-01)

/// What of the play group shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RunFit {
    /// The chip's run time, and its tick while paused.
    pub chip: [bool; 2],
    /// The run target, and its words (the stop button's while a run stops).
    pub target: [bool; 2],
}

/// The forms of the play group, the widest first; Play, Pause and Stop are in all of them.
const RUN_FITS: [RunFit; 5] = [
    RunFit {
        chip: [true, true],
        target: [true, true],
    },
    RunFit {
        chip: [true, true],
        target: [true, false],
    },
    RunFit {
        chip: [true, true],
        target: [false, false],
    },
    RunFit {
        chip: [true, false],
        target: [false, false],
    },
    RunFit {
        chip: [false, false],
        target: [false, false],
    },
]; // fixed: labels before icons, the run's own numbers last

/// The parts of the title bar, by place.
const PART_BRAND: usize = 0; // fixed: the place in the bar
const PART_MENUS: usize = 1; // fixed: the place in the bar
const PART_WORKSPACES: usize = 2; // fixed: the place in the bar
const PART_RUN: usize = 3; // fixed: the place in the bar
const PART_LAYOUT: usize = 4; // fixed: the place in the bar

/// What the title bar gives up, in order, until it fits: labels before icons, the workspaces
/// before the run target, Play, Pause and Stop never.
const STEPS: [Step; 10] = [
    (PART_WORKSPACES, 1),
    (PART_WORKSPACES, 2),
    (PART_BRAND, 1),
    (PART_LAYOUT, 1),
    (PART_WORKSPACES, 3),
    (PART_RUN, 1),
    (PART_RUN, 2),
    (PART_MENUS, 1),
    (PART_RUN, 3),
    (PART_RUN, 4),
]; // fixed: SA-7's order

/// The title bar: product, menus, the workspace switcher, the play group and the layout button,
/// and the menu of what does not fit. Laid over the top of the root and declared after the body,
/// so the menus it holds, which overflow it, are hit before the panels.
#[must_use]
pub fn header(of: &Menus<'_>, ruler: &Ruler<'_>, theme: &Theme, m: &Metrics) -> Widget {
    let shared = of.shared;
    let lists = menu_lists(of);
    let menus = crate::look::in_bar(menus(&lists, m), theme);
    let mut style = LayoutStyle::row();
    style.height = Len::Px(TITLE_BAR_H);
    style.padding = Edges::xy(Len::Px(crate::look::BAR_PAD), Len::Px(0.0));
    style.position = Position::Absolute(Edges {
        start: Len::Px(0.0),
        end: Len::Px(0.0),
        top: Len::Px(0.0),
        bottom: Len::Auto,
    });
    if let Container::Stack(s) = &mut style.container {
        s.align = Align::Center;
        s.gap = Len::Px(crate::look::TITLE_BAR_GAP);
    }
    let bar = Widget::new(
        Decl::named(HEADER, NodeKind::Container).overrides(crate::look::bar_fill(theme)),
    )
    .with_layout(style)
    .with_props(NodeProps::new().hit(HitMode::Children).overflow());
    // The workspaces and the run belong to an open project; the start screen has the logo and
    // the menus (hub.md 4.1).
    if shared.project.is_none() {
        return bar.child(brand(theme, Some(HUB_NAME))).child(menus);
    }
    let shown = of.panels.preset();
    let parts = vec![
        Part {
            forms: vec![brand(theme, None)],
            fold_at: usize::MAX,
            folded: Vec::new(),
        },
        Part {
            forms: vec![menus],
            fold_at: 1,
            folded: lists
                .into_iter()
                .map(|(id, title_key, entries)| MenuEntry::Submenu {
                    id: id.to_owned(),
                    title_key,
                    entries,
                })
                .collect(),
        },
        Part {
            forms: [Labels::All, Labels::Shown, Labels::None]
                .into_iter()
                .map(|labels| workspaces(shared, shown, labels, theme))
                .collect(),
            fold_at: 3,
            folded: workspace_entries(of, shown),
        },
        Part {
            forms: RUN_FITS
                .iter()
                .map(|fit| run_bar(shared, theme, *fit))
                .collect(),
            fold_at: 2,
            folded: vec![of.target_menu()],
        },
        Part {
            forms: vec![layout_button(theme)],
            fold_at: 1,
            folded: vec![MenuEntry::Submenu {
                id: LAYOUT.to_owned(),
                title_key: shared.text("menu.layout", &[]),
                entries: of.layout_entries(),
            }],
        },
    ];
    let gap = crate::look::TITLE_BAR_GAP;
    // The two spacers around the workspaces have a gap each too.
    let room = ruler.width - 2.0 * crate::look::BAR_PAD - 2.0 * gap;
    let folded = fold(parts, &STEPS, (gap, room), ruler, shared, theme);
    let mut bar = bar;
    for (i, part) in folded.parts.into_iter().enumerate() {
        if i == PART_WORKSPACES {
            bar = bar.child(spacer("left", theme));
        }
        bar = bar.children(part);
        if i == PART_WORKSPACES {
            bar = bar.child(spacer("right", theme));
        }
    }
    bar.children(folded.more)
}

impl Menus<'_> {
    /// The run targets, the chosen one ticked.
    fn target_entries(&self) -> Vec<MenuEntry> {
        let chosen = self.shared.play.mode();
        [PlayMode::Game, PlayMode::Window, PlayMode::Headless]
            .into_iter()
            .map(|mode| {
                let title = self.shared.text(target_look(mode).0, &[]);
                let mut spec = MenuItemSpec::new(mode.key(), &title);
                spec.checked = Some(mode == chosen);
                spec.command = Some((PLAY_MODE.to_owned(), obj(&[("mode", text(mode.key()))])));
                MenuEntry::Item(spec)
            })
            .collect()
    }

    /// The run target as a submenu.
    pub(super) fn target_menu(&self) -> MenuEntry {
        MenuEntry::Submenu {
            id: TARGET.to_owned(),
            title_key: self.shared.text("run.target", &[]),
            entries: self.target_entries(),
        }
    }

    /// The menu under the run target's button.
    #[must_use]
    pub fn target_popup(&self) -> Widget {
        menu(TARGET_MENU, &Metrics::default(), &self.target_entries())
    }
}

/// The words and the icon of a run target.
fn target_look(mode: PlayMode) -> (&'static str, StudioIcon) {
    match mode {
        PlayMode::Game => ("panel.game", StudioIcon::Interface),
        PlayMode::Window => ("run.target.window", StudioIcon::Layout),
        PlayMode::Headless => ("run.target.headless", StudioIcon::Terminal),
    }
}

/// The workspaces as items of the menu.
fn workspace_entries(of: &Menus<'_>, chosen: Option<Preset>) -> Vec<MenuEntry> {
    let mut entries: Vec<MenuEntry> = WORKSPACE_LIST
        .iter()
        .map(|(name, key, _)| {
            let preset = preset_of(name);
            let mut spec = MenuItemSpec::new(name, &of.shared.text(key, &[]));
            spec.checked = Some(preset.is_some() && preset == chosen);
            spec.enabled = preset.is_some();
            spec.command = preset.map(|p| (p.command().to_owned(), obj(&[])));
            MenuEntry::Item(spec)
        })
        .collect();
    let mut save = of.item(LAYOUT_SAVE);
    if let MenuEntry::Item(spec) = &mut save {
        "ws_add".clone_into(&mut spec.id);
    }
    entries.push(save);
    entries
}

/// The layout preset of a workspace.
fn preset_of(workspace: &str) -> Option<Preset> {
    let mut all = Preset::ALL.into_iter();
    all.find(|p| workspace.strip_prefix("ws_") == Some(p.word()))
}

/// Which workspaces show their names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Labels {
    All,
    Shown,
    None,
}

/// The engine's mark at the left of the bar, in `accent` (visual language 9.6), and `name` after
/// it when given (the Hub's header, hub.md 4.1).
fn brand(theme: &Theme, name: Option<&str>) -> Widget {
    let mut style = LayoutStyle::row();
    style.shrink = 0.0;
    style.padding = Edges::all(Len::Px(0.0));
    if let Container::Stack(s) = &mut style.container {
        s.align = Align::Center;
        s.gap = Len::Space(atlas_ui_style::tokens::Space::Sm);
    }
    let accent = theme.color(ColorRole::Accent);
    let brand =
        Widget::new(Decl::named(BRAND, NodeKind::Container).overrides(crate::look::no_fill(theme)))
            .with_layout(style)
            .with_props(NodeProps::new().hit(HitMode::Pass))
            .child(icon_in(
                "logo",
                StudioIcon::Logo,
                crate::look::ICON_BAR,
                accent,
            ));
    match name {
        // The name is body text in `text` (`Component::Text`), as the wordmark (visual
        // language 9.6).
        Some(name) => {
            let mut s = LayoutStyle::for_kind(NodeKind::Label);
            s.shrink = 0.0;
            brand.child(
                Widget::new(
                    Decl::named("name", NodeKind::Label)
                        .component(Component::Text)
                        .text(name),
                )
                .with_layout(s),
            )
        }
        None => brand,
    }
}

/// The workspace switcher: the workspaces of the one list, those that are presets with the shown
/// one selected, the others disabled (L-studio-29); `+` saves the layout under a name.
fn workspaces(shared: &Shared, chosen: Option<Preset>, labels: Labels, theme: &Theme) -> Widget {
    let mut group = bar_group(WORKSPACES, crate::look::GROUP_GAP, theme)
        .with_access(Access::new(Role::TabList, "workspace.list"));
    for (name, key, icon) in WORKSPACE_LIST {
        let preset = preset_of(name);
        let on = preset.is_some() && preset == chosen;
        let named = labels == Labels::All || labels == Labels::Shown && on;
        let title = if named {
            shared.text(key, &[])
        } else {
            String::new()
        };
        let access = Access {
            selected: Some(on),
            disabled: preset.is_none(),
            ..Access::new(Role::Tab, key)
        };
        let button = bar_button(
            name,
            Some((icon, ICON_LIST)),
            &title,
            access,
            preset.map(|p| (p.command(), obj(&[]))),
            theme,
            GROUP_BUTTON_H,
        );
        group = group.child(match preset {
            Some(p) => with_tooltip(button, &format!("cmd.{}", p.command())),
            None => with_tooltip(button, key),
        });
    }
    group.child(crate::look::icon_button(
        "ws_add",
        StudioIcon::Plus,
        "cmd.studio.layout.save",
        Some((LAYOUT_SAVE, obj(&[]))),
        theme,
    ))
}

/// The layout button at the right end of the bar: it opens the menu of layouts.
fn layout_button(theme: &Theme) -> Widget {
    crate::look::icon_button(
        LAYOUT,
        StudioIcon::Layout,
        "header.layout",
        Some((LAYOUT_MENU, obj(&[]))),
        theme,
    )
}

/// The run's chip in the title bar while a run is live (studio-ux-v2 section 3.3): the run time
/// in mono (`00:12`) and, while paused and when `tick`, the tick of the last frame. No words.
#[must_use]
pub fn play_chip(shared: &Shared, tick: bool) -> Option<Widget> {
    let play = &shared.play;
    if !play.state().is_live() {
        return None;
    }
    let secs = play.run_time().as_secs();
    let mut style = LayoutStyle::row();
    style.shrink = 0.0;
    if let Container::Stack(s) = &mut style.container {
        s.align = Align::Center;
        s.gap = Len::Px(crate::look::CHIP_GAP);
    }
    let badge = |name: &str, t: &str| {
        Widget::new(
            Decl::named(name, NodeKind::Label)
                .text(t)
                .component(Component::Badge),
        )
        .with_layout(LayoutStyle {
            shrink: 0.0,
            ..LayoutStyle::for_kind(NodeKind::Label)
        })
    };
    let time = format!("{:02}:{:02}", secs / 60, secs % 60);
    let mut chip = Widget::new(Decl::named(CHIP, NodeKind::Container))
        .with_layout(style)
        .child(badge("time", &time));
    let paused = play.state() == PlayState::Paused;
    if let Some(frame) = play.game().frame().filter(|_| paused && tick) {
        chip = chip.child(badge("tick", &frame.tick.to_string()));
    }
    Some(chip)
}

/// The play group (the canvas's) with what `fit` says: the run's chip, the accent Play button,
/// Pause, Stop, Restart while a run is live, and the run target, which names where Play shows
/// the run (the Game panel, a window or nowhere) and opens the menu of them; a disabled Play says
/// why on hover. Play from here is in the Run menu.
#[must_use]
pub fn run_bar(shared: &Shared, theme: &Theme, fit: RunFit) -> Widget {
    let [time, tick] = fit.chip;
    let chip = play_chip(shared, tick).filter(|_| time);
    let m = Metrics::default();
    let mut bar = bar_group(RUN_BAR, crate::look::GROUP_GAP, theme);
    if let Some(chip) = chip {
        bar = bar.child(chip);
    }
    let mut fixed = LayoutStyle::row();
    fixed.width = Len::Px(PLAY_W);
    fixed.height = Len::Px(GROUP_BUTTON_H);
    fixed.shrink = 0.0;
    if let Container::Stack(s) = &mut fixed.container {
        s.align = Align::Center;
        s.justify = Justify::Center;
    }
    let tip = format!("cmd.{PLAY}");
    let play = atlas_ui::widgets::button(
        "play",
        &m,
        ButtonStyle::Primary,
        "",
        None,
        Some((PLAY, obj(&[]))),
    )
    .with_layout(fixed)
    .with_access(Access::new(Role::Button, &tip))
    .child(icon_in(
        "icon",
        StudioIcon::Play,
        ICON_LIST,
        theme.color(ColorRole::TextOnAccent),
    ));
    let state = shared.play.state();
    let why = (state == PlayState::Unavailable).then(|| {
        let code = shared.play.refused().unwrap_or_default();
        shared.text("run.unavailable", &[("code", code)])
    });
    bar = bar.child(with_tooltip(play, why.as_deref().unwrap_or(&tip)));
    let tip = format!("cmd.{PAUSE}");
    // Pressed in while the run is paused: it is the button that lets it go on.
    let pause = crate::look::icon_button(
        "pause",
        StudioIcon::Pause,
        &tip,
        Some((PAUSE, obj(&[]))),
        theme,
    )
    .with_access(Access {
        selected: Some(state == PlayState::Paused),
        ..Access::new(Role::Button, &tip)
    });
    bar = bar.child(pause);
    let tip = format!("cmd.{STOP}");
    let stop = Some((STOP, obj(&[])));
    if state == PlayState::Stopping {
        // The run was asked to stop; the target, which changes nothing now, makes room.
        let access = Access {
            disabled: true,
            ..Access::new(Role::Button, "run.stopping")
        };
        let (icon, text) = match fit.target {
            [true, true] => (None, shared.text("run.stopping", &[])),
            _ => (Some((StudioIcon::Stop, ICON_LIST)), String::new()),
        };
        let b = bar_button("stop", icon, &text, access, stop, theme, GROUP_BUTTON_H);
        return bar.child(with_tooltip(b, "run.stopping"));
    }
    bar = bar.child(crate::look::icon_button(
        "stop",
        StudioIcon::Stop,
        &tip,
        stop,
        theme,
    ));
    if state.is_live() {
        // Restart is there only while there is a run to restart (its command's `when`).
        let tip = format!("cmd.{PLAY_RESTART}");
        let restart = Some((PLAY_RESTART, obj(&[])));
        bar = bar.child(crate::look::icon_button(
            "restart",
            StudioIcon::Restart,
            &tip,
            restart,
            theme,
        ));
    }
    let [shown, named] = fit.target;
    if !shown {
        return bar;
    }
    bar.child(target_button(shared, theme, named))
}

/// The run target's button: its words when `named`, else its icon, and the chevron of its menu.
fn target_button(shared: &Shared, theme: &Theme, named: bool) -> Widget {
    let (target, icon) = target_look(shared.play.mode());
    let (icon, text) = if named {
        (None, shared.text(target, &[]))
    } else {
        (Some((icon, ICON_LIST)), String::new())
    };
    let tip = "run.target";
    let b = bar_button(
        TARGET,
        icon,
        &text,
        Access::new(Role::Button, tip),
        Some((PLAY_TARGET, obj(&[]))),
        theme,
        GROUP_BUTTON_H,
    )
    .child(icon_in(
        "chevron",
        StudioIcon::ChevronDown,
        ICON_LIST,
        theme.color(ColorRole::TextTertiary),
    ));
    with_tooltip(b, tip)
}

#[cfg(test)]
mod tests {
    use super::{target_look, PlayMode};

    #[test]
    fn headless_target_shows_terminal() {
        // A run with no picture is a prompt in a frame, not the script brackets (ICN-1).
        let icon = |mode| target_look(mode).1.name();
        assert_eq!(icon(PlayMode::Headless), "terminal");
        assert_eq!(icon(PlayMode::Game), "interface");
        assert_eq!(icon(PlayMode::Window), "layout");
    }
}
