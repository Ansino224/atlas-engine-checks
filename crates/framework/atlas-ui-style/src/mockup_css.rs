//! The mockup kit: one CSS file with every value of the Studio theme, written from the same
//! tables the Studio draws with, so an HTML mockup starts from the Studio's true values.
//!
//! The file holds the bundled faces (`@font-face`, by a path relative to the kit's folder), the
//! colour roles of [`Theme::studio`], the type steps with the Studio's type bump, the spacing,
//! radius, icon, shadow and motion scales, the canvas sizes ([`CanvasSize`]) and one class per
//! component (`.ui-<component>`, with `.is-<state>` for the states that change it) drawn from
//! [`resolve`] at compact density. Write it with
//! `cargo run -p atlas-ui-style --example mockup_css`; a test keeps the committed copy equal to
//! [`mockup_css`]. Design: `docs/design/studio/ui-fidelity.md` section 5.1.

use std::fmt::Write;

use crate::component::{resolve, Component, StyleValues};
use crate::stroke_icons::ICON_STROKE;
use crate::theme::{ColorRole, Theme};
use crate::tokens::{
    CanvasSize, Density, Duration, Elevation, FontFamily, IconSize, Radius, Space, State, TypeStep,
};

macro_rules! w {
    ($out:expr, $($arg:tt)*) => {{
        // Writing to a String cannot fail.
        let _ = write!($out, $($arg)*);
    }};
}

/// Where the kit lives, from the repository root.
pub const KIT_PATH: &str = "docs/design/studio/mockup-kit/atlas-studio.css";

/// One bundled font face of the Studio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Face {
    /// The CSS family name.
    pub family: &'static str,
    /// The CSS weight.
    pub weight: u16,
    /// The file, relative to the kit's folder.
    pub url: &'static str,
}

/// The faces the Studio bundles (`crates/tools/atlas-studio/fonts/`, studio-visual-language
/// section 6.1): Inter 400, 500, 600 and `JetBrains` Mono 400, 500.
pub const FACES: [Face; 5] = [
    Face {
        family: "Inter",
        weight: 400,
        url: "../../../../crates/tools/atlas-studio/fonts/inter/Inter-Regular.ttf",
    },
    Face {
        family: "Inter",
        weight: 500,
        url: "../../../../crates/tools/atlas-studio/fonts/inter/Inter-Medium.ttf",
    },
    Face {
        family: "Inter",
        weight: 600,
        url: "../../../../crates/tools/atlas-studio/fonts/inter/Inter-SemiBold.ttf",
    },
    Face {
        family: "JetBrains Mono",
        weight: 400,
        url: "../../../../crates/tools/atlas-studio/fonts/jetbrains-mono/JetBrainsMono-Regular.ttf",
    },
    Face {
        family: "JetBrains Mono",
        weight: 500,
        url: "../../../../crates/tools/atlas-studio/fonts/jetbrains-mono/JetBrainsMono-Medium.ttf",
    },
]; // fixed: the bundled font files of the Studio

/// The density the Studio draws at.
const DENSITY: Density = Density::Compact; // fixed: the Studio's default density (section 7.2)

fn dashed(name: &str) -> String {
    name.replace('_', "-")
}

fn radius(px: u8) -> String {
    if px == u8::MAX {
        "999px".to_owned()
    } else {
        format!("{px}px")
    }
}

fn shadow(e: Elevation) -> String {
    let s = e.shadow();
    if s.alpha_pct == 0 {
        "none".to_owned()
    } else {
        format!(
            "0 {}px {}px rgba(0,0,0,0.{:02})",
            s.offset_y, s.blur, s.alpha_pct
        )
    }
}

fn em(milli: i8) -> String {
    format!("{:.3}em", f64::from(milli) / 1000.0)
}

/// The CSS `border-width` of a component: a tab marks the current one with a thicker bottom
/// edge, strips draw one hairline, everything else draws all four sides.
fn edge(c: Component, s: State, width: u8) -> String {
    match c {
        Component::Tab => {
            let bottom = if s == State::Selected {
                width.saturating_mul(2)
            } else {
                width
            };
            format!("0 0 {bottom}px 0")
        }
        Component::Toolbar | Component::TableHeader => format!("0 0 {width}px 0"),
        Component::StatusBar => format!("{width}px 0 0 0"),
        _ => format!("{width}px"),
    }
}

fn faces(out: &mut String) {
    for face in FACES {
        w!(
            out,
            "@font-face{{font-family:\"{}\";font-style:normal;font-weight:{};src:url(\"{}\") format(\"truetype\")}}\n",
            face.family,
            face.weight,
            face.url
        );
    }
}

fn root(out: &mut String, theme: &Theme) {
    out.push_str(":root{\n");
    w!(out, "--font-ui:\"Inter\",{};\n", FontFamily::Ui.stack());
    w!(
        out,
        "--font-mono:\"JetBrains Mono\",{};\n",
        FontFamily::Mono.stack()
    );
    for role in ColorRole::ALL {
        w!(out, "--{}:{};\n", dashed(role.name()), theme.color(role));
    }
    for step in TypeStep::ALL {
        w!(
            out,
            "--type-{0}-size:{1}px;--type-{0}-line:{2}px;--type-{0}-tracking:{3};\n",
            step.name(),
            step.size_bumped(DENSITY, theme.type_bump()),
            step.line_height_bumped(DENSITY, theme.type_bump()),
            em(step.letter_spacing_milli())
        );
    }
    for s in Space::ALL {
        w!(out, "--space-{}:{}px;\n", s.name(), s.px());
    }
    for r in Radius::ALL {
        w!(out, "--radius-{}:{};\n", r.name(), radius(r.px()));
    }
    for i in IconSize::ALL {
        w!(out, "--icon-{}:{}px;\n", i.name(), i.px());
    }
    w!(out, "--icon-stroke:{ICON_STROKE};\n");
    for e in Elevation::ALL {
        w!(out, "--shadow-{}:{};\n", e.name(), shadow(e));
    }
    for d in Duration::ALL {
        w!(out, "--duration-{}:{}ms;\n", d.name(), d.ms(false));
    }
    for size in CanvasSize::ALL {
        w!(out, "--size-{}:{}px;\n", size.name(), size.px());
    }
    out.push_str("}\n");
}

fn base(out: &mut String) {
    out.push_str("*,*::before,*::after{box-sizing:border-box}\n");
    out.push_str("html,body{margin:0}\n");
    out.push_str("body{background:var(--bg-app);color:var(--text);font-family:var(--font-ui);font-size:var(--type-body-size);line-height:var(--type-body-line)}\n");
    for step in TypeStep::ALL {
        w!(
            out,
            ".type-{0}{{font-size:var(--type-{0}-size);line-height:var(--type-{0}-line);letter-spacing:var(--type-{0}-tracking)}}\n",
            step.name()
        );
    }
    out.push_str(".mono{font-family:var(--font-mono)}\n");
    out.push_str(".tabular{font-variant-numeric:tabular-nums}\n");
    out.push_str(".ui-icon{width:var(--icon-sm);height:var(--icon-sm);flex:none;fill:none;stroke:currentColor;stroke-width:var(--icon-stroke);stroke-linecap:round;stroke-linejoin:round}\n");
}

/// The colour part of a component's look: what a state changes.
fn paint(out: &mut String, c: Component, s: State, v: &StyleValues) {
    w!(
        out,
        "color:{};background:{};border-color:{};border-style:{};border-width:{}",
        v.fg,
        v.bg,
        v.border,
        if v.border_dashed { "dashed" } else { "solid" },
        edge(c, s, v.border_width)
    );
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
    if v.opacity_pct < 100 {
        w!(out, ";opacity:{}", f64::from(v.opacity_pct) / 100.0);
    }
}

fn painted(c: Component, s: State, v: &StyleValues) -> String {
    let mut text = String::new();
    paint(&mut text, c, s, v);
    text
}

fn components(out: &mut String, theme: &Theme) {
    for c in Component::ALL {
        let class = format!(".ui-{}", dashed(c.name()));
        let rest = resolve(c, State::Rest, theme, DENSITY);
        w!(
            out,
            "{class}{{padding:{}px {}px;min-height:{}px;min-width:{}px;font-family:var(--font-{});font-size:{}px;line-height:{}px;font-weight:{};letter-spacing:{};font-variant-numeric:{};border-radius:{};gap:{}px;box-shadow:{};",
            rest.pad_y,
            rest.pad_x,
            rest.min_height,
            rest.min_width,
            rest.font_family.name(),
            rest.font_size,
            rest.line_height,
            rest.font_weight,
            em(rest.letter_spacing_milli),
            if rest.tabular { "tabular-nums" } else { "normal" },
            radius(rest.radius),
            rest.gap,
            shadow(rest.elevation)
        );
        paint(out, c, State::Rest, &rest);
        out.push_str("}\n");
        let at_rest = painted(c, State::Rest, &rest);
        for s in State::ALL {
            let v = resolve(c, s, theme, DENSITY);
            let look = painted(c, s, &v);
            if s != State::Rest && look != at_rest {
                w!(out, "{class}.is-{}{{{look}}}\n", s.name());
            }
        }
    }
}

/// The kit's text: plain ASCII, the same for the same tables.
#[must_use]
pub fn mockup_css() -> String {
    let theme = Theme::studio();
    let mut out = String::with_capacity(64 * 1024);
    w!(
        out,
        "/* atlas-studio.css: the Atlas Studio mockup kit, written by `cargo run -p atlas-ui-style --example mockup_css` from Theme::studio(). Do not edit; see docs/design/studio/ui-fidelity.md section 5. */\n"
    );
    faces(&mut out);
    root(&mut out, &theme);
    base(&mut out);
    components(&mut out, &theme);
    out
}
