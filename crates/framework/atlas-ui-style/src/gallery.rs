//! The style gallery: one static HTML page that shows every token and every component in every
//! state in all themes.
//!
//! It is a reference rendering produced from the same data the engine uses ([`resolve`] and the
//! token tables), not the engine UI: the page has no script, no external file and no font
//! download, so it opens from disk and its text can be compared byte for byte in CI. Regenerate
//! it with `cargo run -p atlas-ui-style --example gallery > docs/reference/ui-gallery.html`.

use std::fmt::Write;

use crate::audit::{role_pairs, Need};
use crate::color::{contrast_ratio, Oklch};
use crate::component::{checks, resolve, surface_role, Boundary, Component};
use crate::gallery_showcase::showcase;
use crate::gallery_tokens::{controls, icons_section, palettes, type_section};
use crate::responsive::{
    breakpoint_for_width, property_layout, Breakpoint, Collapse, PropertyLayout,
};
use crate::theme::{ColorRole, Theme, ThemeKind};
use crate::tokens::{
    Density, Duration, Easing, Elevation, FontFamily, IconSize, Radius, Space, State, TypeStep,
    ZLayer,
};

macro_rules! w {
    ($out:expr, $($arg:tt)*) => {{
        // Writing to a String cannot fail.
        let _ = write!($out, $($arg)*);
    }};
}

const STYLE: &str = include_str!("gallery.css");

fn var(role: ColorRole) -> String {
    format!("--{}", role.name().replace('_', "-"))
}

fn px(radius: u8) -> String {
    if radius == 255 {
        "999px".to_string()
    } else {
        format!("{radius}px")
    }
}

fn shadow(e: Elevation) -> String {
    let s = e.shadow();
    if s.alpha_pct == 0 {
        "none".to_string()
    } else {
        format!(
            "0 {}px {}px rgba(0,0,0,0.{:02})",
            s.offset_y, s.blur, s.alpha_pct
        )
    }
}

fn shape(c: Component) -> &'static str {
    use Component as C;
    match c {
        C::Checkbox | C::Radio => "k-check",
        C::Switch => "k-switch",
        C::Slider | C::RangeSlider | C::ProgressBar => "k-track",
        C::Spinner => "k-spinner",
        C::Splitter => "k-splitter",
        C::ScrollThumb => "k-thumb",
        C::ColorSwatch => "k-swatch",
        C::CurveFrame => "k-curve",
        C::MenuItem
        | C::TreeRow
        | C::TableRow
        | C::PropertyRow
        | C::Breadcrumb
        | C::GroupHeader
        | C::ListRow
        | C::PaletteRow
        | C::PaletteInput
        | C::SidebarItem => "k-row",
        C::Tab | C::DockTab => "k-tab",
        C::ContextMenu
        | C::Submenu
        | C::Popover
        | C::ColorPicker
        | C::Dialog
        | C::Toast
        | C::Tooltip
        | C::Panel
        | C::DockPanel
        | C::EmptyState
        | C::Toolbar
        | C::MenuBar
        | C::StatusBar
        | C::CommandPalette
        | C::SectionLabel
        | C::Text
        | C::FieldLabel
        | C::MonoText
        | C::FieldText
        | C::TableHeader => "k-surface",
        _ => "k-box",
    }
}

fn inner(c: Component) -> &'static str {
    use Component as C;
    match c {
        C::Checkbox | C::Radio | C::Switch | C::Spinner | C::Splitter | C::ScrollThumb | C::ColorSwatch => "",
        C::Slider | C::ProgressBar => "<i></i>",
        C::RangeSlider => "<i class=\"r\"></i>",
        C::CurveFrame => "<svg viewBox=\"0 0 40 20\" width=\"40\" height=\"20\"><path d=\"M0 18 C14 18 22 2 40 2\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\"/></svg>",
        C::ButtonPrimary => "Apply",
        C::ButtonSecondary => "Cancel",
        C::ButtonGhost => "Browse",
        C::ButtonDanger => "Delete",
        C::ButtonIcon => "+",
        C::ToggleButton => "Snap",
        C::TextField => "Crane",
        C::NumberField => "1.50 m",
        C::SearchField => "Search",
        C::VectorField => "0 &nbsp; 1 &nbsp; 0",
        C::Dropdown => "Linear &#9662;",
        C::ComboBox => "Preset &#9662;",
        C::MenuBar => "File &nbsp; Edit &nbsp; View",
        C::ContextMenu | C::Submenu => "Duplicate",
        C::MenuItem => "Rename",
        C::Tab | C::DockTab => "Scene",
        C::TreeRow => "&#9656; Layer: Props",
        C::TableHeader => "Name &#9650;",
        C::TableRow => "crate_wood_01.png",
        C::PropertyRow => "Position",
        C::Tag => "static",
        C::Badge => "3",
        C::Tooltip => "Move (W)",
        C::Popover | C::ColorPicker => "Options",
        C::Dialog => "Delete 3 assets?",
        C::Toast => "Saved harbor.scene",
        C::Toolbar => "&#9654; &nbsp; &#10074;&#10074;",
        C::Breadcrumb => "Project / Scenes",
        C::StatusBar => "2.9 ms",
        C::EmptyState => "No scene is open",
        C::Panel => "Panel",
        C::DockPanel => "Hierarchy",
        C::ErrorText => "ATL-UIS-0010 not a colour",
        C::Keycap => "K",
        C::FilterChip => "+ Filter",
        C::GroupHeader => "Running &nbsp; 3",
        C::ListRow => "ATL-T-0231 &nbsp; Import textures",
        C::PaletteRow => "Open scene",
        C::PaletteInput => "Search commands",
        C::CommandPalette => "Command palette",
        C::SidebarItem => "Tasks",
        C::SectionLabel => "Suggestions",
        C::Text => "Tower",
        C::FieldLabel => "Mass",
        C::MonoText => "72.50",
        C::FieldText => "Crate_01",
    }
}

pub(crate) fn swatches(out: &mut String, theme: &Theme) {
    out.push_str("<div class=\"swatches\">");
    for role in ColorRole::ALL {
        let c = theme.color(role);
        let o = Oklch::from_rgba(c);
        w!(
            out,
            "<div class=\"sw\"><i style=\"background:var({})\"></i><b>{}</b><code>{}</code><small>L {:.2} C {:.2} h {:.0}</small></div>",
            var(role),
            role.name(),
            c,
            o.l,
            o.c,
            o.h
        );
    }
    out.push_str("</div>");
}

pub(crate) fn contrast_table(out: &mut String, theme: &Theme) {
    let min = theme.kind.minimums();
    out.push_str("<table><thead><tr><th>Foreground</th><th>Background</th><th>Ratio</th><th>Needs</th><th>Result</th></tr></thead><tbody>");
    for pair in role_pairs() {
        let ratio = contrast_ratio(theme.color(pair.fg), theme.color(pair.bg));
        let (need, label) = match pair.need {
            Need::Text => (min.text, "text"),
            Need::Ui => (min.ui, "ui"),
            Need::Disabled => (min.disabled, "disabled"),
            Need::Divider => (min.divider, "divider"),
            Need::Fill => (min.fill, "fill step"),
            Need::Soft => (min.soft, "soft edge"),
        };
        let result = if ratio >= need { "pass" } else { "FAIL" };
        w!(
            out,
            "<tr><td>{}</td><td>{}</td><td>{:.2}</td><td>{:.1} {}</td><td>{}</td></tr>",
            pair.fg.name(),
            pair.bg.name(),
            ratio,
            need,
            label,
            result
        );
    }
    out.push_str("</tbody></table>");
}

/// The CSS `border-width` of a component: tabs mark the current one with a thicker bottom
/// edge, strips draw one hairline, everything else draws all four sides.
fn edge_width(c: Component, s: State, width: u8) -> String {
    use Component as C;
    match c {
        C::Tab | C::DockTab => {
            let bottom = if s == State::Selected {
                width * 2
            } else {
                width
            };
            format!("0 0 {bottom}px 0")
        }
        C::Toolbar | C::TableHeader => format!("0 0 {width}px 0"),
        C::StatusBar => format!("{width}px 0 0 0"),
        _ => format!("{width}px"),
    }
}

fn component_rules(out: &mut String, kind: ThemeKind) {
    let theme = Theme::builtin(kind);
    let scope = format!("[data-theme=\"{}\"]", kind.name());
    for c in Component::ALL {
        for s in State::ALL {
            let v = resolve(c, s, &theme, Density::Comfortable);
            w!(
                out,
                "{scope} .c-{}.s-{}{{color:{};background:{};border-color:{};border-width:{}",
                c.name(),
                s.name(),
                v.fg,
                v.bg,
                v.border,
                edge_width(c, s, v.border_width)
            );
            if v.border_dashed {
                out.push_str(";border-style:dashed");
            }
            if v.divider_width > 0 {
                w!(
                    out,
                    ";border-bottom:{}px solid {}",
                    v.divider_width,
                    v.divider
                );
            }
            if v.focus_ring_width > 0 {
                w!(
                    out,
                    ";outline:{}px solid {};outline-offset:{}px",
                    v.focus_ring_width,
                    v.focus_ring,
                    v.focus_ring_offset
                );
            }
            out.push_str("}\n");
        }
        // Live samples react to the pointer and the keyboard without script.
        let at = |s| resolve(c, s, &theme, Density::Comfortable);
        for (pseudo, state) in [(":hover", State::Hover), (":active", State::Pressed)] {
            let v = at(state);
            w!(
                out,
                "{scope} .live.c-{}.s-rest{pseudo}{{color:{};background:{};border-color:{}}}\n",
                c.name(),
                v.fg,
                v.bg,
                v.border
            );
        }
        let ring = at(State::Focused);
        w!(
            out,
            "{scope} .live.c-{}:focus-visible{{outline:{}px solid {};outline-offset:{}px}}\n",
            c.name(),
            ring.focus_ring_width,
            ring.focus_ring,
            ring.focus_ring_offset
        );
    }
}

fn size_rules(out: &mut String) {
    let theme = Theme::dark();
    for d in Density::ALL {
        let scope = if d == Density::Comfortable {
            String::new()
        } else {
            format!(".d-{} ", d.name())
        };
        for c in Component::ALL {
            let v = resolve(c, State::Rest, &theme, d);
            w!(
                out,
                "{scope}.c-{}{{padding:{}px {}px;min-height:{}px;min-width:{}px;font-size:{}px;line-height:{}px;font-weight:{};font-family:var(--font-{});letter-spacing:{:.3}em;font-variant-numeric:{};border-radius:{};gap:{}px;box-shadow:{}}}\n",
                c.name(),
                v.pad_y,
                v.pad_x,
                v.min_height,
                v.min_width,
                v.font_size,
                v.line_height,
                v.font_weight,
                v.font_family.name(),
                f64::from(v.letter_spacing_milli) / 1000.0,
                if v.tabular { "tabular-nums" } else { "normal" },
                px(v.radius),
                v.gap,
                shadow(v.elevation)
            );
        }
    }
}

fn catalogue(out: &mut String) {
    for c in Component::ALL {
        let surface = var(surface_role(c));
        let promises = checks(c);
        let note = match (promises.text, promises.boundary) {
            (true, Boundary::Edge) => "text and edge",
            (true, Boundary::Fill) => "text and fill",
            (true, Boundary::Soft) => "text and soft edge",
            (false, Boundary::Soft) => "soft edge",
            (true, Boundary::None) => "text",
            (false, Boundary::Edge) => "edge",
            (false, Boundary::Fill) => "fill",
            (false, Boundary::None) => "decorative",
        };
        w!(
            out,
            "<div class=\"row\"><h4>{} <small>{note}</small></h4><div class=\"grid\">",
            c.name()
        );
        for s in State::ALL {
            w!(
                out,
                "<figure><div class=\"cell\" style=\"background:var({surface})\"><div class=\"sp {} c-{} s-{}\">{}</div></div><figcaption>{}</figcaption></figure>",
                shape(c),
                c.name(),
                s.name(),
                inner(c),
                s.name()
            );
        }
        if c == Component::Checkbox {
            w!(
                out,
                "<figure><div class=\"cell\" style=\"background:var({surface})\"><div class=\"sp k-check mixed c-checkbox s-selected\"></div></div><figcaption>mixed</figcaption></figure>"
            );
        }
        out.push_str("</div></div>\n");
    }
}

fn tokens(out: &mut String) {
    out.push_str("<section id=\"tokens\"><h2>Tokens</h2><h3>Spacing</h3><div class=\"bars\">");
    for s in Space::ALL {
        w!(
            out,
            "<div><code>{} {}px</code><i style=\"width:{}px\"></i></div>",
            s.name(),
            s.px(),
            s.px()
        );
    }
    out.push_str("</div><h3>Type</h3><table><thead><tr><th>Step</th><th>Compact</th><th>Comfortable</th><th>Touch</th><th>Sample</th></tr></thead><tbody>");
    for t in TypeStep::ALL {
        w!(out, "<tr><td>{}</td>", t.name());
        for d in Density::ALL {
            w!(out, "<td>{}/{}</td>", t.size(d), t.line_height(d));
        }
        w!(
            out,
            "<td style=\"font-size:{}px\">Aa Bb 0123</td></tr>",
            t.size(Density::Compact)
        );
    }
    out.push_str("</tbody></table><h3>Radius</h3><div class=\"chips\">");
    for r in Radius::ALL {
        w!(
            out,
            "<div><i style=\"border-radius:{}\"></i><code>{} {}</code></div>",
            px(r.px()),
            r.name(),
            r.px()
        );
    }
    out.push_str("</div><h3>Elevation</h3><div class=\"chips\">");
    for e in Elevation::ALL {
        w!(
            out,
            "<div><i class=\"elev\" style=\"box-shadow:{}\"></i><code>{}</code></div>",
            shadow(e),
            e.name()
        );
    }
    out.push_str("</div><h3>Icon sizes</h3><div class=\"chips\">");
    for i in IconSize::ALL {
        w!(out, "<div><i class=\"icon\" style=\"width:{0}px;height:{0}px\"></i><code>{1} {0}px</code></div>", i.px(), i.name());
    }
    out.push_str("</div><h3>Motion</h3><table><thead><tr><th>Duration</th><th>ms</th><th>Reduced motion</th></tr></thead><tbody>");
    for d in Duration::ALL {
        w!(
            out,
            "<tr><td>{}</td><td>{}</td><td>{}</td></tr>",
            d.name(),
            d.ms(false),
            d.ms(true)
        );
    }
    out.push_str("</tbody></table><table><thead><tr><th>Easing</th><th>cubic-bezier</th></tr></thead><tbody>");
    for e in Easing::ALL {
        let [a, b, c, d] = e.bezier();
        w!(
            out,
            "<tr><td>{}</td><td>{a:.2}, {b:.2}, {c:.2}, {d:.2}</td></tr>",
            e.name()
        );
    }
    out.push_str("</tbody></table><h3>Layers</h3><table><thead><tr><th>Layer</th><th>z</th></tr></thead><tbody>");
    for z in ZLayer::ALL {
        w!(out, "<tr><td>{}</td><td>{}</td></tr>", z.name(), z.z());
    }
    out.push_str("</tbody></table><h3>Density</h3><table><thead><tr><th>Density</th><th>Row</th><th>Control</th><th>Space shift</th><th>Font bump</th></tr></thead><tbody>");
    for d in Density::ALL {
        w!(
            out,
            "<tr><td>{}</td><td>{}px</td><td>{}px</td><td>{}</td><td>{}</td></tr>",
            d.name(),
            d.row_height(),
            d.control_height(),
            d.space_shift(),
            d.font_bump()
        );
    }
    out.push_str("</tbody></table><h3>States</h3><p>");
    for s in State::ALL {
        w!(out, "<code>{}</code> ", s.name());
    }
    out.push_str("</p></section>\n");
}

fn responsive(out: &mut String) {
    out.push_str(
        "<section id=\"responsive\"><h2>Responsive</h2><table><thead><tr><th>Collapse</th>",
    );
    for b in Breakpoint::ALL.into_iter().rev() {
        w!(out, "<th>{} &ge;{}</th>", b.name(), b.min_width());
    }
    out.push_str("</tr></thead><tbody>");
    for c in Collapse::ORDER {
        w!(out, "<tr><td>{}</td>", c.name());
        for b in Breakpoint::ALL.into_iter().rev() {
            out.push_str(if c.is_collapsed(b) {
                "<td>collapsed</td>"
            } else {
                "<td>full</td>"
            });
        }
        out.push_str("</tr>");
    }
    out.push_str("</tbody></table><h3>Property row by panel width</h3><div class=\"demo\">");
    for width in [160_u32, 240, 300, 420, 640] {
        let band = breakpoint_for_width(width).name();
        match property_layout(width) {
            PropertyLayout::Side(label) => w!(
                out,
                "<div class=\"panel\" style=\"width:{width}px\"><small>{width}px {band}</small><div class=\"pr\"><span style=\"width:{label}px\">Position</span><span class=\"val\">0.00</span></div></div>"
            ),
            PropertyLayout::Stacked => w!(
                out,
                "<div class=\"panel\" style=\"width:{width}px\"><small>{width}px {band}</small><div class=\"pr stacked\"><span>Position</span><span class=\"val\">0.00</span></div></div>"
            ),
        }
    }
    out.push_str("</div></section>\n");
}

fn densities(out: &mut String) {
    out.push_str("<section id=\"density\"><h2>Density</h2>");
    for d in Density::ALL {
        w!(
            out,
            "<div class=\"stage d-{0}\" data-theme=\"dark\"><h3>{0}</h3><div class=\"inline\">",
            d.name()
        );
        for (c, s) in [
            (Component::ButtonPrimary, State::Rest),
            (Component::ButtonSecondary, State::Rest),
            (Component::TextField, State::Rest),
            (Component::Checkbox, State::Selected),
            (Component::TreeRow, State::Selected),
            (Component::Tab, State::Selected),
        ] {
            w!(
                out,
                "<div class=\"sp {} c-{} s-{}\">{}</div>",
                shape(c),
                c.name(),
                s.name(),
                inner(c)
            );
        }
        out.push_str("</div></div>");
    }
    out.push_str("</section>\n");
}

fn variables(out: &mut String, theme: &Theme) {
    for role in ColorRole::ALL {
        w!(out, "{}:{};", var(role), theme.color(role));
    }
}

fn theme_variables(out: &mut String) {
    // The page itself is light or dark by the system setting; stages carry their own theme.
    w!(
        out,
        ":root{{--font-ui:{};--font-mono:{};",
        FontFamily::Ui.stack(),
        FontFamily::Mono.stack()
    );
    variables(out, &Theme::light());
    out.push_str("}\n@media (prefers-color-scheme:dark){:root{");
    variables(out, &Theme::dark());
    out.push_str("}}\n");
    for kind in ThemeKind::ALL {
        w!(out, "[data-theme=\"{}\"]{{", kind.name());
        variables(out, &Theme::builtin(kind));
        out.push_str("}\n");
    }
}

fn reference(out: &mut String) {
    out.push_str("<section id=\"reference\"><h2>Reference: every component in every state</h2><p class=\"sub\">All components of the catalogue in the eight states, per theme, at comfortable density. The text under each name says what the audit promises for it.</p>");
    for kind in ThemeKind::ALL {
        w!(
            out,
            "<details><summary>{0}</summary><div class=\"stage\" data-theme=\"{0}\"><div class=\"stage-pad\">",
            kind.name()
        );
        catalogue(out);
        out.push_str("</div></div></details>\n");
    }
    out.push_str("</section>\n");
}

/// The complete page.
#[must_use]
pub fn gallery_html() -> String {
    // fixed: the page is about 700 KB; reserving it avoids regrowth while it is written
    let mut out = String::with_capacity(768 << 10);
    out.push_str("<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<meta name=\"color-scheme\" content=\"light dark\">\n<title>Atlas UI style</title>\n<style>\n");
    out.push_str(STYLE);
    theme_variables(&mut out);
    for kind in ThemeKind::ALL {
        component_rules(&mut out, kind);
    }
    size_rules(&mut out);
    out.push_str("</style>\n</head>\n<body>\n<header class=\"bar\"><div class=\"bar-in\"><span class=\"brand\">Atlas UI style</span><nav><a href=\"#showcase\">Studio</a><a href=\"#controls\">Controls</a><a href=\"#palettes\">Colour</a><a href=\"#type\">Type</a><a href=\"#icons\">Icons</a><a href=\"#status\">Status</a><a href=\"#tokens\">Tokens</a><a href=\"#density\">Density</a><a href=\"#responsive\">Responsive</a><a href=\"#reference\">Reference</a></nav><span class=\"src mono\">generated by atlas-ui-style</span></div></header>\n<main>\n");
    out.push_str("<p class=\"lead\"><b>Functional minimalism for a native engine editor.</b> Dense, quiet and keyboard first: one body size, a neutral ramp with one accent, hairline dividers, shadows only on floating layers. Design: studio-visual-language.md. Every sample below is resolved from the same tables the engine uses; light or dark follows your system, each panel is also shown in all three themes.</p>\n");
    showcase(&mut out);
    controls(&mut out);
    palettes(&mut out);
    type_section(&mut out);
    icons_section(&mut out);
    tokens(&mut out);
    densities(&mut out);
    responsive(&mut out);
    reference(&mut out);
    out.push_str("</main>\n</body>\n</html>\n");
    out
}
