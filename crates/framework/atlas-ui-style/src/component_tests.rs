//! Component style resolution.

use crate::color::Rgba;
use crate::component::{
    checks, resolve, resolve_flags, surface_role, Boundary, Component, StateFlags,
};
use crate::theme::{ColorRole, Theme, ThemeKind};
use crate::tokens::{Density, Elevation, FontFamily, Radius, State};

fn dark(c: Component, s: State) -> crate::component::StyleValues {
    resolve(c, s, &Theme::dark(), Density::Comfortable)
}

#[test]
fn component_names_are_unique_and_read_back() {
    let mut names: Vec<&str> = Component::ALL.iter().map(|c| c.name()).collect();
    for c in Component::ALL {
        assert_eq!(Component::from_name(c.name()), Some(c));
    }
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), Component::ALL.len());
    assert_eq!(Component::ALL.len(), 60);
    assert_eq!(Component::from_name("button"), None);
}

#[test]
fn flags_pick_the_state_by_precedence() {
    use StateFlags as F;
    assert_eq!(F::NONE.state(), State::Rest);
    assert_eq!(F::default().state(), State::Rest);
    assert_eq!(F::HOVER.state(), State::Hover);
    assert_eq!(F::HOVER.with(F::FOCUSED).state(), State::Focused);
    assert_eq!(F::FOCUSED.with(F::SELECTED).state(), State::Selected);
    assert_eq!(F::SELECTED.with(F::PRESSED).state(), State::Pressed);
    assert_eq!(F::PRESSED.with(F::ERROR).state(), State::Error);
    assert_eq!(F::ERROR.with(F::LOADING).state(), State::Loading);
    assert_eq!(F::LOADING.with(F::DISABLED).state(), State::Disabled);
    let all = F::HOVER
        .with(F::PRESSED)
        .with(F::FOCUSED)
        .with(F::DISABLED)
        .with(F::SELECTED)
        .with(F::ERROR)
        .with(F::LOADING);
    assert_eq!(all.state(), State::Disabled);
    assert!(all.contains(F::HOVER) && all.contains(F::LOADING));
    assert!(!F::HOVER.contains(F::PRESSED));
    assert!(F::HOVER
        .with(F::PRESSED)
        .contains(F::HOVER.with(F::PRESSED)));
    assert!(!F::HOVER.contains(F::HOVER.with(F::PRESSED)));
}

#[test]
fn a_primary_button_in_every_state() {
    let t = Theme::dark();
    let c = |r| t.color(r);
    let b = |s| dark(Component::ButtonPrimary, s);
    assert_eq!(
        (b(State::Rest).bg, b(State::Rest).fg),
        (c(ColorRole::Accent), c(ColorRole::TextOnAccent))
    );
    assert_eq!(b(State::Hover).bg, c(ColorRole::AccentHover));
    assert_eq!(b(State::Pressed).bg, c(ColorRole::AccentPressed));
    assert_eq!(b(State::Focused).bg, c(ColorRole::Accent));
    assert_eq!(b(State::Selected).bg, c(ColorRole::Accent));
    assert_eq!(b(State::Loading).bg, c(ColorRole::Accent));
    assert_eq!(
        (b(State::Error).bg, b(State::Error).fg),
        (c(ColorRole::Danger), c(ColorRole::TextOnDanger))
    );
    let off = b(State::Disabled);
    assert_eq!(
        (off.fg, off.bg, off.border),
        (
            c(ColorRole::TextDisabled),
            c(ColorRole::BgRaised),
            c(ColorRole::Border)
        )
    );
}

#[test]
fn a_danger_button_uses_the_danger_colours() {
    let t = Theme::dark();
    let b = |s| dark(Component::ButtonDanger, s);
    assert_eq!(b(State::Rest).bg, t.color(ColorRole::Danger));
    assert_eq!(b(State::Hover).bg, t.color(ColorRole::DangerHover));
    assert_eq!(b(State::Pressed).bg, t.color(ColorRole::DangerPressed));
    assert_eq!(b(State::Error).bg, t.color(ColorRole::Danger));
    assert_eq!(b(State::Rest).fg, t.color(ColorRole::TextOnDanger));
}

#[test]
fn secondary_ghost_and_toggle_buttons() {
    let t = Theme::dark();
    let c = |r| t.color(r);
    let s = |st| dark(Component::ButtonSecondary, st);
    assert_eq!(
        (s(State::Rest).bg, s(State::Rest).border),
        (c(ColorRole::BgRaised), c(ColorRole::BorderStrong))
    );
    assert_eq!(s(State::Hover).bg, c(ColorRole::BgHover));
    assert_eq!(s(State::Pressed).bg, c(ColorRole::BgPressed));
    assert_eq!(
        (s(State::Selected).bg, s(State::Selected).border),
        (c(ColorRole::BgSelected), c(ColorRole::Accent))
    );
    assert_eq!(s(State::Error).border, c(ColorRole::Danger));
    let g = |st| dark(Component::ButtonGhost, st);
    assert_eq!(
        g(State::Rest).bg,
        c(ColorRole::BgPanel),
        "a ghost shows its surface"
    );
    assert_eq!(g(State::Hover).bg, c(ColorRole::BgHover));
    assert_eq!(g(State::Pressed).bg, c(ColorRole::BgPressed));
    assert_eq!(g(State::Selected).bg, c(ColorRole::BgSelected));
    assert_eq!(g(State::Error).fg, c(ColorRole::TextDanger));
    assert_eq!(g(State::Disabled).fg, c(ColorRole::TextDisabled));
    assert_eq!(g(State::Rest).border_width, 0);
    let icon = dark(Component::ButtonIcon, State::Rest);
    assert_eq!(icon.min_width, icon.min_height);
    assert_eq!(icon.min_height, 32);
    assert_eq!(dark(Component::ButtonGhost, State::Rest).min_width, 0);
}

#[test]
fn fields_show_state_on_their_edge() {
    let t = Theme::dark();
    let c = |r| t.color(r);
    let f = |s| dark(Component::TextField, s);
    assert_eq!(
        (f(State::Rest).bg, f(State::Rest).border),
        (c(ColorRole::BgInput), c(ColorRole::BorderControl))
    );
    assert_eq!(f(State::Hover).border, c(ColorRole::TextMuted));
    assert_eq!(f(State::Pressed).border, c(ColorRole::Accent));
    assert_eq!(f(State::Focused).border, c(ColorRole::Accent));
    assert_eq!(f(State::Selected).border, c(ColorRole::Accent));
    assert_eq!(f(State::Error).border, c(ColorRole::Danger));
    assert_eq!(f(State::Loading).border, c(ColorRole::BorderControl));
    let off = f(State::Disabled);
    assert_eq!(
        (off.bg, off.fg, off.border),
        (
            c(ColorRole::BgApp),
            c(ColorRole::TextDisabled),
            c(ColorRole::Border)
        )
    );
    assert_eq!(f(State::Rest).fg, c(ColorRole::Text));
}

#[test]
fn toggles_fill_with_the_accent_when_selected() {
    let t = Theme::dark();
    let c = |r| t.color(r);
    for comp in [Component::Checkbox, Component::Radio, Component::Switch] {
        let v = |s| dark(comp, s);
        assert_eq!(
            (v(State::Selected).bg, v(State::Selected).fg),
            (c(ColorRole::Accent), c(ColorRole::TextOnAccent))
        );
        assert_eq!(v(State::Selected).border, c(ColorRole::Accent));
        assert_eq!(
            (v(State::Rest).bg, v(State::Rest).border),
            (c(ColorRole::BgInput), c(ColorRole::BorderControl))
        );
        assert_eq!(v(State::Hover).bg, c(ColorRole::BgHover));
        assert_eq!(v(State::Pressed).bg, c(ColorRole::BgPressed));
        assert_eq!(v(State::Error).border, c(ColorRole::Danger));
        assert_eq!(v(State::Disabled).bg, c(ColorRole::BgApp));
    }
    assert_eq!(dark(Component::Checkbox, State::Rest).radius, 3);
    assert_eq!(dark(Component::Radio, State::Rest).radius, 255);
    assert_eq!(dark(Component::Switch, State::Rest).radius, 255);
}

#[test]
fn rows_tabs_and_chips() {
    let t = Theme::dark();
    let c = |r| t.color(r);
    let row = |s| dark(Component::TreeRow, s);
    assert_eq!(row(State::Rest).bg, c(ColorRole::BgPanel));
    assert_eq!(row(State::Hover).bg, c(ColorRole::BgHover));
    assert_eq!(row(State::Pressed).bg, c(ColorRole::BgPressed));
    assert_eq!(row(State::Selected).bg, c(ColorRole::BgSelected));
    assert_eq!(row(State::Error).fg, c(ColorRole::TextDanger));
    assert_eq!(
        dark(Component::MenuItem, State::Rest).bg,
        c(ColorRole::BgOverlay)
    );
    let tab = |s| dark(Component::Tab, s);
    assert_eq!(
        (tab(State::Rest).bg, tab(State::Rest).fg),
        (c(ColorRole::BgApp), c(ColorRole::TextMuted))
    );
    assert_eq!(
        (tab(State::Selected).bg, tab(State::Selected).fg),
        (c(ColorRole::BgPanel), c(ColorRole::Text))
    );
    // The current tab is marked by an accent underline, nothing else changes colour.
    assert_eq!(tab(State::Selected).border, c(ColorRole::Accent));
    assert_eq!(tab(State::Rest).border, c(ColorRole::Border));
    assert_eq!(tab(State::Hover).bg, c(ColorRole::BgHover));
    assert_eq!(tab(State::Pressed).bg, c(ColorRole::BgPressed));
    assert_eq!(tab(State::Error).fg, c(ColorRole::TextDanger));
    assert_eq!(tab(State::Disabled).fg, c(ColorRole::TextDisabled));
    let tag = |s| dark(Component::Tag, s);
    assert_eq!(tag(State::Selected).border, c(ColorRole::Accent));
    assert_eq!(tag(State::Rest).border, c(ColorRole::BorderStrong));
    // A count badge is neutral: colour is kept for meaning.
    let badge = dark(Component::Badge, State::Rest);
    assert_eq!(
        (badge.bg, badge.fg, badge.font_family),
        (
            c(ColorRole::BgKeycap),
            c(ColorRole::TextMuted),
            FontFamily::Mono
        )
    );
}

#[test]
fn surfaces_tracks_and_handles() {
    let t = Theme::dark();
    let c = |r| t.color(r);
    assert_eq!(
        dark(Component::Dialog, State::Rest).bg,
        c(ColorRole::BgOverlay)
    );
    assert_eq!(
        dark(Component::Toast, State::Error).border,
        c(ColorRole::Danger)
    );
    assert_eq!(
        dark(Component::Panel, State::Selected).border,
        c(ColorRole::Accent)
    );
    assert_eq!(
        dark(Component::Panel, State::Disabled).fg,
        c(ColorRole::TextDisabled)
    );
    assert_eq!(
        dark(Component::ErrorText, State::Rest).fg,
        c(ColorRole::TextDanger)
    );
    assert_eq!(
        dark(Component::EmptyState, State::Rest).fg,
        c(ColorRole::TextMuted)
    );
    assert_eq!(
        dark(Component::TableHeader, State::Rest).bg,
        c(ColorRole::BgBand)
    );
    assert_eq!(dark(Component::TableHeader, State::Rest).font_weight, 500);
    let slider = |s| dark(Component::Slider, s);
    assert_eq!(slider(State::Rest).fg, c(ColorRole::Accent));
    assert_eq!(slider(State::Hover).fg, c(ColorRole::AccentHover));
    assert_eq!(slider(State::Pressed).fg, c(ColorRole::AccentPressed));
    assert_eq!(slider(State::Error).fg, c(ColorRole::Danger));
    assert_eq!(slider(State::Disabled).fg, c(ColorRole::Border));
    let split = |s| dark(Component::Splitter, s);
    assert_eq!(split(State::Rest).bg, c(ColorRole::Border));
    assert_eq!(split(State::Hover).bg, c(ColorRole::Accent));
    assert_eq!(split(State::Focused).bg, c(ColorRole::Accent));
    assert_eq!(split(State::Pressed).bg, c(ColorRole::AccentPressed));
    assert_eq!(split(State::Rest).min_height, 4);
    let thumb = |s| dark(Component::ScrollThumb, s);
    assert_eq!(thumb(State::Rest).bg, c(ColorRole::BorderControl));
    assert_eq!(thumb(State::Hover).bg, c(ColorRole::TextMuted));
    assert_eq!(thumb(State::Pressed).bg, c(ColorRole::Text));
    assert_eq!(thumb(State::Rest).min_height, 8);
    assert_eq!(dark(Component::ProgressBar, State::Rest).min_height, 6);
}

#[test]
fn sizes_per_density() {
    let t = Theme::dark();
    let at = |c, d| resolve(c, State::Rest, &t, d);
    let b = at(Component::ButtonPrimary, Density::Comfortable);
    assert_eq!((b.min_height, b.pad_x, b.pad_y, b.gap), (32, 16, 7, 8));
    assert_eq!(
        (
            b.font_size,
            b.line_height,
            b.font_weight,
            b.radius,
            b.border_width
        ),
        (13, 18, 500, 4, 1)
    );
    assert_eq!(
        (b.icon_size, b.opacity_pct, b.elevation),
        (16, 100, Elevation::Flat)
    );
    let compact = at(Component::ButtonPrimary, Density::Compact);
    assert_eq!(
        (
            compact.min_height,
            compact.pad_x,
            compact.pad_y,
            compact.gap
        ),
        (24, 12, 3, 4)
    );
    assert_eq!((compact.font_size, compact.line_height), (13, 18));
    let touch = at(Component::ButtonPrimary, Density::Touch);
    assert_eq!(
        (
            touch.min_height,
            touch.pad_x,
            touch.icon_size,
            touch.font_size
        ),
        (44, 24, 24, 15)
    );
    assert_eq!(at(Component::TreeRow, Density::Compact).min_height, 24);
    assert_eq!(at(Component::TreeRow, Density::Touch).min_height, 44);
    assert_eq!(at(Component::Panel, Density::Compact).min_height, 0);
    // Auto-height components take their padding from the scale.
    let panel = at(Component::Panel, Density::Compact);
    assert_eq!((panel.pad_x, panel.pad_y), (8, 8));
    let panel_c = at(Component::Panel, Density::Comfortable);
    assert_eq!((panel_c.pad_x, panel_c.pad_y), (12, 12));
    let badge = at(Component::Badge, Density::Compact);
    assert_eq!(
        (badge.pad_x, badge.pad_y, badge.font_size, badge.radius),
        (4, 2, 11, 255)
    );
    let bar = at(Component::ProgressBar, Density::Compact);
    assert_eq!(bar.pad_y, 0, "a thin bar has no vertical padding");
}

#[test]
fn colours_do_not_depend_on_density_and_sizes_do_not_depend_on_theme() {
    for comp in Component::ALL {
        for state in State::ALL {
            let a = resolve(comp, state, &Theme::dark(), Density::Compact);
            let b = resolve(comp, state, &Theme::dark(), Density::Touch);
            assert_eq!(
                (a.fg, a.bg, a.border, a.surface),
                (b.fg, b.bg, b.border, b.surface),
                "{comp:?} {state:?}"
            );
            let l = resolve(comp, state, &Theme::light(), Density::Compact);
            assert_eq!(
                (a.min_height, a.pad_x, a.font_size),
                (l.min_height, l.pad_x, l.font_size)
            );
            assert_ne!(a.surface, l.surface, "{comp:?}: the themes must differ");
        }
    }
}

#[test]
fn controls_meet_the_target_size_in_every_density() {
    let t = Theme::dark();
    for comp in [
        Component::ButtonPrimary,
        Component::ButtonSecondary,
        Component::ButtonGhost,
        Component::ButtonDanger,
        Component::ButtonIcon,
        Component::ToggleButton,
        Component::Checkbox,
        Component::Radio,
        Component::Switch,
        Component::TextField,
        Component::NumberField,
        Component::SearchField,
        Component::VectorField,
        Component::Dropdown,
        Component::ComboBox,
        Component::Slider,
        Component::Tab,
        Component::DockTab,
        Component::MenuBar,
    ] {
        for d in Density::ALL {
            let v = resolve(comp, State::Rest, &t, d);
            assert_eq!(v.min_height, d.control_height(), "{comp:?} {d:?}");
        }
    }
}

#[test]
fn the_focus_ring_shows_only_when_focused() {
    for comp in Component::ALL {
        for state in State::ALL {
            let v = dark(comp, state);
            assert_eq!(
                v.focus_ring_width,
                if state == State::Focused { 2 } else { 0 },
                "{comp:?} {state:?}"
            );
            assert_eq!(v.focus_ring, Theme::dark().color(ColorRole::FocusRing));
            assert_eq!(v.focus_ring_offset, 1);
        }
    }
    let high = resolve(
        Component::TextField,
        State::Focused,
        &Theme::high_contrast(),
        Density::Comfortable,
    );
    assert_eq!(
        (high.focus_ring_width, high.border_width),
        (3, 2),
        "high contrast draws thicker lines"
    );
}

#[test]
fn flags_keep_the_ring_on_top_of_any_state_but_not_when_disabled() {
    use StateFlags as F;
    let t = Theme::dark();
    let d = Density::Comfortable;
    let hovered = resolve_flags(Component::TextField, F::HOVER.with(F::FOCUSED), &t, d);
    assert_eq!(hovered.focus_ring_width, 2);
    let errored = resolve_flags(Component::TextField, F::ERROR.with(F::FOCUSED), &t, d);
    assert_eq!(
        (errored.focus_ring_width, errored.border),
        (2, t.color(ColorRole::Danger))
    );
    let off = resolve_flags(Component::TextField, F::DISABLED.with(F::FOCUSED), &t, d);
    assert_eq!(off.focus_ring_width, 0);
    let plain = resolve_flags(Component::TextField, F::HOVER, &t, d);
    assert_eq!(plain, resolve(Component::TextField, State::Hover, &t, d));
    let high = resolve_flags(
        Component::TextField,
        F::PRESSED.with(F::FOCUSED),
        &Theme::high_contrast(),
        d,
    );
    assert_eq!(high.focus_ring_width, 3);
}

#[test]
fn only_the_loading_state_is_busy() {
    for comp in Component::ALL {
        for state in State::ALL {
            assert_eq!(dark(comp, state).busy, state == State::Loading);
        }
    }
}

#[test]
fn states_are_visibly_different_from_rest() {
    for comp in [
        Component::ButtonPrimary,
        Component::ButtonSecondary,
        Component::ButtonGhost,
        Component::ButtonDanger,
        Component::TextField,
        Component::Checkbox,
        Component::TreeRow,
        Component::Tab,
        Component::Tag,
    ] {
        let rest = dark(comp, State::Rest);
        for state in [State::Hover, State::Pressed, State::Disabled] {
            let v = dark(comp, state);
            assert!(
                (v.fg, v.bg, v.border) != (rest.fg, rest.bg, rest.border),
                "{comp:?} {state:?} looks like rest"
            );
        }
        assert_ne!(
            (dark(comp, State::Hover).bg, dark(comp, State::Hover).border),
            (
                dark(comp, State::Pressed).bg,
                dark(comp, State::Pressed).border
            ),
            "{comp:?}: hover and pressed differ"
        );
    }
}

#[test]
fn elevation_and_surfaces_follow_the_component() {
    assert_eq!(
        dark(Component::Dialog, State::Rest).elevation,
        Elevation::Dialog
    );
    assert_eq!(
        dark(Component::Toast, State::Rest).elevation,
        Elevation::Toast
    );
    assert_eq!(
        dark(Component::ContextMenu, State::Rest).elevation,
        Elevation::Menu
    );
    assert_eq!(
        dark(Component::Tooltip, State::Rest).elevation,
        Elevation::Menu
    );
    assert_eq!(
        dark(Component::Panel, State::Rest).elevation,
        Elevation::Flat
    );
    assert_eq!(surface_role(Component::MenuItem), ColorRole::BgOverlay);
    assert_eq!(surface_role(Component::Tab), ColorRole::BgApp);
    assert_eq!(surface_role(Component::StatusBar), ColorRole::BgApp);
    assert_eq!(surface_role(Component::TextField), ColorRole::BgPanel);
    let v = dark(Component::MenuItem, State::Rest);
    assert_eq!(v.surface, Theme::dark().color(ColorRole::BgOverlay));
}

#[test]
fn contrast_promises_are_declared_for_the_right_components() {
    assert_eq!(checks(Component::ButtonPrimary).boundary, Boundary::Fill);
    assert!(checks(Component::ButtonPrimary).text);
    assert_eq!(checks(Component::TextField).boundary, Boundary::Edge);
    // Buttons, chips and keycaps are named by their label: a soft edge is enough.
    for soft in [
        Component::ButtonSecondary,
        Component::ToggleButton,
        Component::Tag,
        Component::Keycap,
        Component::FilterChip,
    ] {
        assert_eq!(checks(soft).boundary, Boundary::Soft, "{soft:?}");
        assert!(checks(soft).text);
    }
    assert_eq!(checks(Component::ButtonGhost).boundary, Boundary::None);
    assert!(!checks(Component::Slider).text);
    assert_eq!(checks(Component::Slider).boundary, Boundary::Edge);
    assert_eq!(checks(Component::ScrollThumb).boundary, Boundary::Fill);
    assert!(!checks(Component::Spinner).text);
    assert_eq!(checks(Component::Spinner).boundary, Boundary::None);
}

#[test]
fn custom_themes_flow_through() {
    let pink = Rgba::rgb(255, 0, 128);
    let theme = Theme::builtin(ThemeKind::Dark).with(ColorRole::Accent, pink);
    let v = resolve(
        Component::ButtonPrimary,
        State::Rest,
        &theme,
        Density::Compact,
    );
    assert_eq!(v.bg, pink);
}

#[test]
fn adding_a_flag_twice_keeps_it_set() {
    let hover = StateFlags::HOVER;
    assert_eq!(hover.with(hover), hover);
    assert!(hover.with(hover).contains(hover));
    assert!(hover.with(StateFlags::FOCUSED).contains(hover));
}

#[test]
fn a_keycap_is_a_small_mono_chip_with_a_soft_edge() {
    let t = Theme::dark();
    let c = |r| t.color(r);
    let k = dark(Component::Keycap, State::Rest);
    assert_eq!(
        (k.bg, k.fg, k.border, k.surface),
        (
            c(ColorRole::BgKeycap),
            c(ColorRole::TextMuted),
            c(ColorRole::BorderStrong),
            c(ColorRole::BgOverlay)
        )
    );
    assert_eq!((k.font_family, k.tabular), (FontFamily::Mono, true));
    assert_eq!((k.radius, k.font_size, k.min_height), (3, 11, 18));
    assert_eq!(
        k.min_width, 18,
        "a keycap is never narrower than it is tall"
    );
    assert_eq!(k.border_width, 1);
}

#[test]
fn the_add_filter_chip_is_dashed_until_a_filter_is_applied() {
    let t = Theme::dark();
    let c = |r| t.color(r);
    let rest = dark(Component::FilterChip, State::Rest);
    assert!(rest.border_dashed);
    assert_eq!(
        (rest.bg, rest.fg, rest.border),
        (
            c(ColorRole::BgPanel),
            c(ColorRole::TextMuted),
            c(ColorRole::BorderStrong)
        )
    );
    let hover = dark(Component::FilterChip, State::Hover);
    assert_eq!(
        (hover.bg, hover.fg),
        (c(ColorRole::BgHover), c(ColorRole::Text))
    );
    assert!(hover.border_dashed);
    let applied = dark(Component::FilterChip, State::Selected);
    assert!(!applied.border_dashed, "an applied filter has a solid edge");
    assert_eq!(applied.bg, c(ColorRole::BgSelected));
    // Only the filter chip is ever dashed.
    for comp in Component::ALL {
        for state in State::ALL {
            if dark(comp, state).border_dashed {
                assert_eq!(comp, Component::FilterChip);
            }
        }
    }
}

#[test]
fn grouped_lists_use_a_band_rows_and_hairline_dividers() {
    let t = Theme::dark();
    let c = |r| t.color(r);
    let head = dark(Component::GroupHeader, State::Rest);
    assert_eq!(
        (head.bg, head.fg, head.surface),
        (
            c(ColorRole::BgBand),
            c(ColorRole::Text),
            c(ColorRole::BgPanel)
        )
    );
    assert_eq!((head.font_weight, head.min_height), (500, 32));
    assert_eq!(
        dark(Component::GroupHeader, State::Hover).bg,
        c(ColorRole::BgHover)
    );
    let row = |s| dark(Component::ListRow, s);
    assert_eq!(row(State::Rest).bg, c(ColorRole::BgPanel));
    assert_eq!(row(State::Hover).bg, c(ColorRole::BgHover));
    assert_eq!(row(State::Selected).bg, c(ColorRole::BgSelected));
    assert_eq!(
        (row(State::Rest).divider, row(State::Rest).divider_width),
        (c(ColorRole::Border), 1)
    );
    assert_eq!(row(State::Rest).min_height, 38);
    assert_eq!(
        row(State::Rest).radius,
        0,
        "list rows are divided, not rounded"
    );
    // Tables and trees are divided too; chips and buttons are not.
    assert_eq!(dark(Component::TableRow, State::Rest).divider_width, 1);
    assert_eq!(dark(Component::ButtonPrimary, State::Rest).divider_width, 0);
    let high = resolve(
        Component::ListRow,
        State::Rest,
        &Theme::high_contrast(),
        Density::Comfortable,
    );
    assert_eq!(high.divider_width, 2);
}

#[test]
fn the_command_palette_is_a_floating_panel_with_rounded_rows() {
    let t = Theme::dark();
    let c = |r| t.color(r);
    let panel = dark(Component::CommandPalette, State::Rest);
    assert_eq!(panel.bg, c(ColorRole::BgOverlay));
    assert_eq!(panel.radius, Radius::X2l.px());
    assert_eq!(panel.elevation, Elevation::Dialog);
    assert_eq!(panel.border, c(ColorRole::Border));
    let row = |s| dark(Component::PaletteRow, s);
    assert_eq!(row(State::Rest).bg, c(ColorRole::BgOverlay));
    assert_eq!(row(State::Selected).bg, c(ColorRole::BgSelected));
    assert_eq!(row(State::Hover).bg, c(ColorRole::BgHover));
    assert_eq!(row(State::Rest).radius, Radius::Lg.px());
    assert_eq!(row(State::Rest).min_height, 38);
    assert_eq!(row(State::Rest).divider_width, 0);
    let input = dark(Component::PaletteInput, State::Rest);
    assert_eq!(
        (input.bg, input.border_width, input.min_height),
        (c(ColorRole::BgOverlay), 0, 52)
    );
    assert_eq!(
        input.font_size, 16,
        "the search field is the largest text on screen"
    );
    let label = dark(Component::SectionLabel, State::Rest);
    assert_eq!(
        (label.fg, label.font_size, label.font_weight),
        (c(ColorRole::TextTertiary), 11, 500)
    );
}

#[test]
fn sidebar_items_are_quiet_until_pointed_at() {
    let t = Theme::dark();
    let c = |r| t.color(r);
    let item = |s| dark(Component::SidebarItem, s);
    assert_eq!(item(State::Rest).fg, c(ColorRole::TextMuted));
    assert_eq!(item(State::Rest).bg, c(ColorRole::BgApp));
    assert_eq!(item(State::Hover).fg, c(ColorRole::Text));
    assert_eq!(item(State::Hover).bg, c(ColorRole::BgHover));
    assert_eq!(item(State::Selected).bg, c(ColorRole::BgSelected));
    assert_eq!(item(State::Selected).fg, c(ColorRole::Text));
    assert_eq!(item(State::Rest).min_height, 32);
    assert_eq!(item(State::Rest).radius, Radius::Lg.px());
    assert_eq!(surface_role(Component::SidebarItem), ColorRole::BgApp);
}

#[test]
fn shape_rules_of_the_visual_language_hold_for_every_component() {
    let floating = [
        Component::ContextMenu,
        Component::Submenu,
        Component::Popover,
        Component::ColorPicker,
        Component::Tooltip,
        Component::Dialog,
        Component::Toast,
        Component::CommandPalette,
    ];
    for comp in Component::ALL {
        let v = dark(comp, State::Rest);
        if floating.contains(&comp) {
            assert!(v.radius <= 10, "{comp:?}");
            assert_ne!(v.elevation, Elevation::Flat, "{comp:?} floats");
        } else if comp == Component::DockPanel {
            // A panel card of the dock: the panel radius, flat like every panel.
            assert_eq!(v.radius, Radius::Xl.px(), "{comp:?}");
            assert_eq!(v.elevation, Elevation::Flat, "{comp:?} is flat");
        } else {
            // Controls: at most 6 px, or a pill or circle. Never a shadow.
            assert!(
                v.radius <= 6 || v.radius == 255,
                "{comp:?} radius {}",
                v.radius
            );
            assert_eq!(v.elevation, Elevation::Flat, "{comp:?} is flat");
        }
        // Light and high contrast follow the same shape rules.
        for theme in [Theme::light(), Theme::high_contrast()] {
            let o = resolve(comp, State::Rest, &theme, Density::Compact);
            assert_eq!(o.elevation, v.elevation);
        }
    }
}

#[test]
fn type_roles_follow_the_hierarchy_by_weight_and_tone() {
    // Weight and tone carry hierarchy: group headers and buttons are medium, running text is
    // regular, ids and keys are mono, numbers that line up are tabular.
    assert_eq!(dark(Component::ButtonPrimary, State::Rest).font_weight, 500);
    assert_eq!(dark(Component::TreeRow, State::Rest).font_weight, 400);
    assert_eq!(
        dark(Component::TableRow, State::Rest).font_family,
        FontFamily::Ui
    );
    assert!(dark(Component::NumberField, State::Rest).tabular);
    assert!(dark(Component::VectorField, State::Rest).tabular);
    assert!(dark(Component::StatusBar, State::Rest).tabular);
    assert!(!dark(Component::TextField, State::Rest).tabular);
    let caption = dark(Component::SectionLabel, State::Rest);
    assert_eq!(caption.letter_spacing_milli, 10);
    assert_eq!(
        dark(Component::TextField, State::Rest).letter_spacing_milli,
        0
    );
    assert!(
        dark(Component::EmptyState, State::Rest).letter_spacing_milli < 0,
        "larger text tightens"
    );
    // A row of the same density has one height whatever its kind of content.
    for density in Density::ALL {
        let t = Theme::dark();
        let h = |comp| resolve(comp, State::Rest, &t, density).min_height;
        assert_eq!(h(Component::ListRow), density.list_row_height());
        assert_eq!(h(Component::PaletteRow), density.list_row_height());
        assert_eq!(h(Component::GroupHeader), density.group_header_height());
        assert_eq!(h(Component::SidebarItem), density.nav_item_height());
        assert_eq!(h(Component::PaletteInput), density.palette_input_height());
    }
}
