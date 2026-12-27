//! The system part of the gallery: the colour ramps, a controls specimen, the type scale, the
//! icon set and the status rings, all drawn from the token tables of the crate.

use std::fmt::Write;

use crate::gallery::{contrast_table, swatches};
use crate::gallery_showcase::{icon, key, ring};
use crate::icons::Icon;
use crate::status::Status;
use crate::theme::{ColorRole, Theme, ThemeKind};
use crate::tokens::{Density, FontFamily, TypeStep, Weight};

macro_rules! w {
    ($out:expr, $($arg:tt)*) => {{
        // Writing to a String cannot fail.
        let _ = write!($out, $($arg)*);
    }};
}

fn var(role: ColorRole) -> String {
    format!("--{}", role.name().replace('_', "-"))
}

const SURFACE_STEPS: [ColorRole; 10] = [
    ColorRole::BgApp,
    ColorRole::BgInput,
    ColorRole::BgPanel,
    ColorRole::BgBand,
    ColorRole::BgOverlay,
    ColorRole::BgRaised,
    ColorRole::BgHover,
    ColorRole::BgPressed,
    ColorRole::BgSelected,
    ColorRole::BgKeycap,
];

const LINE_STEPS: [ColorRole; 3] = [
    ColorRole::Border,
    ColorRole::BorderStrong,
    ColorRole::BorderControl,
];

const TEXT_STEPS: [(ColorRole, &str); 4] = [
    (ColorRole::Text, "Primary: names, values, titles"),
    (
        ColorRole::TextMuted,
        "Secondary: labels, subtitles, inactive tabs",
    ),
    (
        ColorRole::TextTertiary,
        "Tertiary: ids, units, hints, section labels",
    ),
    (ColorRole::TextDisabled, "Disabled: unavailable controls"),
];

fn sample(class: &str, label: &str) -> String {
    format!("<div class=\"sp {class} live\" tabindex=\"0\">{label}</div>")
}

fn spec_row(out: &mut String, name: &str, items: &[String]) {
    w!(out, "<div class=\"spec-row\"><small>{name}</small>");
    for item in items {
        out.push_str(item);
    }
    out.push_str("</div>");
}

fn controls_stage(out: &mut String, kind: ThemeKind) {
    w!(
        out,
        "<div class=\"stage d-compact\" data-theme=\"{}\"><div class=\"stage-head\"><b>{}</b><span>compact density</span></div><div class=\"stage-pad\">",
        kind.name(),
        kind.name()
    );
    spec_row(
        out,
        "Buttons",
        &[
            sample("c-button_primary s-rest", "Apply"),
            sample("c-button_secondary s-rest", "Cancel"),
            sample("c-button_ghost s-rest", "Browse"),
            sample("c-button_danger s-rest", "Delete 3 assets"),
            format!(
                "<div class=\"sp c-button_icon s-rest live\" tabindex=\"0\">{}</div>",
                icon(Icon::Settings)
            ),
            sample("c-toggle_button s-selected", "Snap"),
            sample("c-button_secondary s-disabled", "Export"),
            sample("c-button_secondary s-loading", "Importing"),
        ],
    );
    spec_row(
        out,
        "Chips",
        &[
            format!(
                "<div class=\"sp m-btn c-filter_chip s-rest live\" tabindex=\"0\">{}Filter</div>",
                icon(Icon::Plus)
            ),
            format!(
                "<div class=\"sp m-btn c-filter_chip s-selected live\" tabindex=\"0\"><span class=\"t-muted\">type</span> Texture {}</div>",
                icon(Icon::Close)
            ),
            sample("c-tag s-rest", "static"),
            sample("c-badge s-rest", "12"),
            sample("c-badge s-rest", "ATL-0142"),
        ],
    );
    spec_row(
        out,
        "Keycaps",
        &[
            format!("{}{}", key("Ctrl"), key("K")),
            format!("{}{}", key("Shift"), key("F5")),
            key("Enter"),
            key("Tab"),
        ],
    );
    spec_row(
        out,
        "Fields",
        &[
            "<div class=\"sp c-text_field s-rest field-w\" style=\"justify-content:flex-start\">Crane</div>".to_string(),
            "<div class=\"sp c-text_field s-focused field-w\" style=\"justify-content:flex-start\">Crane_2</div>".to_string(),
            "<div class=\"sp c-text_field s-error field-w\" style=\"justify-content:flex-start\">1.8 m</div>".to_string(),
            format!(
                "<div class=\"sp c-search_field s-rest field-w\" style=\"justify-content:flex-start;gap:8px\">{}<span class=\"t-tert\">Search</span></div>",
                icon(Icon::Search)
            ),
            "<div class=\"sp c-number_field s-rest\" style=\"min-width:96px;justify-content:flex-end\">72.0</div><span class=\"unit mono t-tert\">kg</span>".to_string(),
            "<div class=\"sp c-dropdown s-rest field-w\" style=\"justify-content:space-between\"><span>Linear</span><span>&#9662;</span></div>".to_string(),
        ],
    );
    spec_row(
        out,
        "Choice",
        &[
            "<div class=\"sp k-check c-checkbox s-rest\"></div>".to_string(),
            "<div class=\"sp k-check c-checkbox s-selected\"></div>".to_string(),
            "<div class=\"sp k-check mixed c-checkbox s-selected\"></div>".to_string(),
            "<div class=\"sp k-check c-radio s-selected\"></div>".to_string(),
            "<div class=\"sp k-switch c-switch s-selected\"></div>".to_string(),
            "<div class=\"sp k-switch c-switch s-rest\"></div>".to_string(),
        ],
    );
    let rings: Vec<String> = Status::ALL
        .iter()
        .map(|s| format!("<span class=\"inline\" style=\"gap:6px\">{}<span class=\"t-muted\">{}</span></span>", ring(*s), s.name()))
        .collect();
    spec_row(out, "Status", &rings);
    out.push_str("<div class=\"spec-row\"><small>Tabs</small><div style=\"display:flex;flex:1;min-width:260px;background:var(--bg-app)\"><div class=\"sp m-tab c-tab s-selected live\" tabindex=\"0\">harbor.scene</div><div class=\"sp m-tab c-tab s-rest live\" tabindex=\"0\">props.scene</div><div class=\"sp m-tab c-tab s-rest live\" tabindex=\"0\">Console</div></div></div>");
    out.push_str("<div class=\"sp c-toast s-rest\" style=\"max-width:360px;flex-direction:row;gap:12px;align-items:flex-start\">");
    out.push_str(&ring(Status::Failed));
    out.push_str("<span><span class=\"t-w5\">Export failed</span><br><span class=\"t-muted\">ATL-EXPORT-0003: the project has no icon.</span></span></div>");
    out.push_str("</div></div>\n");
}

/// The controls specimen: buttons, chips, keycaps, fields, choice controls, status rings and a
/// toast in every theme.
pub(crate) fn controls(out: &mut String) {
    out.push_str("<section id=\"controls\"><h2>Controls</h2><p class=\"sub\">Compact density, rest state unless named. One primary button at most per panel; secondary buttons have a soft edge; fields keep the 3:1 edge because nothing else names them.</p>");
    for kind in ThemeKind::ALL {
        controls_stage(out, kind);
    }
    out.push_str("</section>\n");
}

fn ramp(out: &mut String, theme: &Theme, roles: &[ColorRole]) {
    out.push_str("<div class=\"ramp\">");
    for role in roles {
        w!(
            out,
            "<div style=\"background:var({});color:var(--text-muted)\"><b>{}</b><code>{}</code></div>",
            var(*role),
            role.name(),
            theme.color(*role)
        );
    }
    out.push_str("</div>");
}

/// The colour system: neutral steps, line steps, text steps and the semantic colours, with the
/// full role table and the contrast table of each theme one click away.
pub(crate) fn palettes(out: &mut String) {
    out.push_str("<section id=\"palettes\"><h2>Colour</h2><p class=\"sub\">Seventeen named neutral steps with one job each, one accent and three semantic colours. Colour carries meaning only: selection is a lighter grey, the accent marks focus, the current tab and the primary action.</p>");
    for kind in ThemeKind::ALL {
        let theme = Theme::builtin(kind);
        w!(
            out,
            "<div class=\"stage\" id=\"{0}\" data-theme=\"{0}\"><div class=\"stage-head\"><b>{0}</b><span>{1}</span></div><div class=\"stage-pad\"><h4>Surfaces</h4>",
            kind.name(),
            format!(
                "text {}:1, edges {}:1, dividers {}:1",
                kind.minimums().text,
                kind.minimums().ui,
                kind.minimums().divider
            )
        );
        ramp(out, &theme, &SURFACE_STEPS);
        out.push_str("<h3>Lines</h3>");
        ramp(out, &theme, &LINE_STEPS);
        out.push_str("<h3>Text</h3>");
        for (role, what) in TEXT_STEPS {
            w!(
                out,
                "<div class=\"type-row\" style=\"background:var(--bg-panel)\"><small>{}</small><span style=\"color:var({})\">{what} <span class=\"mono\">{}</span></span></div>",
                role.name(),
                var(role),
                theme.color(role)
            );
        }
        out.push_str("<h3>Accent and semantics</h3><div class=\"ramp\">");
        for (role, on) in [
            (ColorRole::Accent, ColorRole::TextOnAccent),
            (ColorRole::Success, ColorRole::TextOnStatus),
            (ColorRole::Warning, ColorRole::TextOnStatus),
            (ColorRole::Danger, ColorRole::TextOnDanger),
            (ColorRole::FocusRing, ColorRole::TextOnAccent),
        ] {
            w!(
                out,
                "<div style=\"background:var({});color:var({})\"><b>{}</b><code>{}</code></div>",
                var(role),
                var(on),
                role.name(),
                theme.color(role)
            );
        }
        out.push_str("</div><details><summary>All 32 roles with OKLCH values</summary>");
        swatches(out, &theme);
        out.push_str("</details><details><summary>Contrast of every audited pair</summary>");
        contrast_table(out, &theme);
        out.push_str("</details></div></div>\n");
    }
    out.push_str("</section>\n");
}

/// The type system: families, the scale at compact density, weights and tabular figures.
pub(crate) fn type_section(out: &mut String) {
    out.push_str("<section id=\"type\"><h2>Type</h2><p class=\"sub\">Hierarchy comes from weight and tone before size: one 13 px body carries almost everything. Ids and numbers are mono or tabular so columns line up. Atlas Studio bundles Inter and JetBrains Mono (SIL Open Font License 1.1); this page names the system stacks.</p>");
    out.push_str("<div class=\"stage\" data-theme=\"dark\"><div class=\"stage-head\"><b>scale</b><span>compact density, dark</span></div><div class=\"stage-pad\">");
    for step in TypeStep::ALL {
        let (size, line) = (
            step.size(Density::Compact),
            step.line_height(Density::Compact),
        );
        let weight = match step {
            TypeStep::Caption | TypeStep::Subtitle | TypeStep::Title => Weight::Medium,
            TypeStep::Label | TypeStep::Body => Weight::Regular,
            TypeStep::Heading | TypeStep::Display => Weight::Semibold,
        };
        w!(
            out,
            "<div class=\"type-row\"><small>{} {size}/{line}</small><span style=\"font-size:{size}px;line-height:{line}px;font-weight:{};letter-spacing:{:.3}em\">Hierarchy and inspector for the harbor scene</span></div>",
            step.name(),
            weight.value(),
            f64::from(step.letter_spacing_milli()) / 1000.0
        );
    }
    out.push_str("<h3>Weights and tones</h3>");
    for weight in Weight::ALL {
        w!(
            out,
            "<div class=\"type-row\"><small>{} {}</small><span style=\"font-weight:{}\">Crane <span class=\"t-muted\">Gameplay</span> <span class=\"t-tert\">entity 0x2f9a</span></span></div>",
            weight.name(),
            weight.value(),
            weight.value()
        );
    }
    out.push_str("<h3>Mono and tabular figures</h3><div class=\"type-row\"><small>mono</small><span class=\"mono\">ATL-FORMAT-0003 &nbsp; a7f3c2 &nbsp; textures/props/crate_wood_01.png</span></div>");
    out.push_str("<div class=\"type-row\"><small>tabular</small><span class=\"num\">0.35 m<br>12.80 m<br>1,204.06 m</span></div>");
    out.push_str("<h3>Families</h3>");
    for f in FontFamily::ALL {
        w!(
            out,
            "<div class=\"type-row\"><small>{}</small><code style=\"white-space:normal\">{}</code></div>",
            f.name(),
            f.stack().replace('"', "&quot;")
        );
    }
    out.push_str("</div></div></section>\n");
}

/// The icon set and the status rings.
pub(crate) fn icons_section(out: &mut String) {
    out.push_str("<section id=\"icons\"><h2>Icons</h2><p class=\"sub\">Thin line icons on a 16 px grid, 1.5 px stroke, round caps and joins, one colour (the text tone of the row). Drawn in-house for the ten-window minimum editor; each is one path.</p>");
    out.push_str("<div class=\"stage\" data-theme=\"dark\"><div class=\"icons\">");
    for i in Icon::ALL {
        w!(out, "<div>{}<code>{}</code></div>", icon(i), i.name());
    }
    out.push_str("</div></div></section>\n");
    out.push_str("<section id=\"status\"><h2>Status rings</h2><p class=\"sub\">One shape and one colour per status, so colour is never the only signal. Idle and queued stay neutral; the accent is for running.</p>");
    for kind in ThemeKind::ALL {
        w!(
            out,
            "<div class=\"stage\" data-theme=\"{0}\"><div class=\"stage-head\"><b>{0}</b></div><div class=\"stage-pad\"><div class=\"inline\" style=\"gap:24px\">",
            kind.name()
        );
        for s in Status::ALL {
            w!(
                out,
                "<span class=\"inline\" style=\"gap:8px\">{}<span>{}</span></span>",
                ring(s),
                s.name()
            );
        }
        out.push_str("</div></div></div>");
    }
    out.push_str("</section>\n");
}
