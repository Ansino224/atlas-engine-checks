//! The showcase part of the gallery: Studio panels drawn from the style library with real
//! engine content (a task centre with a sidebar and a grouped list, the command palette, the
//! hierarchy and the inspector). Every box is a component class (`c-name s-state`) whose colours,
//! sizes, radius and type come from [`crate::resolve`], so the page is a reference rendering of
//! the system, not a separate drawing.

use std::fmt::Write;

use crate::icons::Icon;
use crate::status::Status;
use crate::theme::ThemeKind;

macro_rules! w {
    ($out:expr, $($arg:tt)*) => {{
        // Writing to a String cannot fail.
        let _ = write!($out, $($arg)*);
    }};
}

/// An icon as an inline `svg` (16 px grid, stroked with the text colour).
pub(crate) fn icon(i: Icon) -> String {
    format!(
        "<svg class=\"ic\" viewBox=\"0 0 16 16\" width=\"16\" height=\"16\" aria-hidden=\"true\"><path d=\"{}\"/></svg>",
        i.path()
    )
}

/// A status ring as an inline `svg` with its own colour class.
pub(crate) fn ring(s: Status) -> String {
    format!(
        "<svg class=\"ic ring st-{n}\" viewBox=\"0 0 16 16\" width=\"16\" height=\"16\" role=\"img\" aria-label=\"{n}\">{g}</svg>",
        n = s.name(),
        g = s.glyph().svg()
    )
}

/// A keycap chip.
pub(crate) fn key(text: &str) -> String {
    format!("<kbd class=\"sp c-keycap s-rest\">{text}</kbd>")
}

fn button(component: &str, label: &str, icon_name: Option<Icon>) -> String {
    let glyph = icon_name.map(icon).unwrap_or_default();
    format!("<div class=\"sp m-btn c-{component} s-rest live\" tabindex=\"0\">{glyph}{label}</div>")
}

fn icon_button(i: Icon, state: &str) -> String {
    format!(
        "<div class=\"sp c-button_icon s-{state} live\" tabindex=\"0\" title=\"{}\">{}</div>",
        i.name(),
        icon(i)
    )
}

fn nav_item(i: Icon, label: &str, state: &str, keys: &[&str], hover_more: bool) -> String {
    let mut end = String::new();
    for k in keys {
        end.push_str(&key(k));
    }
    if hover_more {
        w!(end, "<span class=\"more\">{}</span>", icon(Icon::More));
    }
    format!(
        "<div class=\"sp m-item c-sidebar_item s-{state} live\" tabindex=\"0\">{}<span class=\"grow\">{label}</span><span class=\"end\">{end}</span></div>",
        icon(i)
    )
}

fn group(status: Status, name: &str, count: u32, open: bool) -> String {
    let chev = if open {
        Icon::ChevronDown
    } else {
        Icon::ChevronRight
    };
    format!(
        "<div class=\"sp m-group c-group_header s-rest live\" tabindex=\"0\"><span class=\"chev\">{}</span>{}<span>{name}</span><span class=\"t-tert num\">{count}</span></div>",
        icon(chev),
        ring(status)
    )
}

fn task_row(
    id: &str,
    status: Status,
    title: &str,
    right: &str,
    state: &str,
    danger: bool,
) -> String {
    let tone = if danger { "t-danger" } else { "t-tert" };
    format!(
        "<div class=\"sp m-row c-list_row s-{state} live\" tabindex=\"0\"><span class=\"id\">{id}</span>{}<span class=\"grow\">{title}</span><span class=\"end {tone} mono\">{right}</span></div>",
        ring(status)
    )
}

fn stage_head(out: &mut String, kind: ThemeKind, what: &str) {
    w!(
        out,
        "<div class=\"stage-head\"><b>{}</b><span>{what}</span></div>",
        kind.name()
    );
}

#[expect(
    clippy::too_many_lines,
    reason = "one page section is easier to audit as one flat list of rows"
)]
fn tasks_window(out: &mut String, kind: ThemeKind) {
    w!(
        out,
        "<div class=\"stage showcase d-compact\" data-theme=\"{}\">",
        kind.name()
    );
    stage_head(out, kind, "Task centre: sidebar and grouped list");
    out.push_str("<div class=\"win\"><nav class=\"side\" aria-label=\"Studio\">");
    w!(
        out,
        "<div class=\"side-head\"><b>harbor-demo</b><span class=\"t-tert mono\">0.1.0</span></div><div class=\"side-actions\">{}{}</div>",
        button("button_secondary", "New", Some(Icon::Plus)).replace("m-btn ", "m-btn m-btn-full "),
        icon_button(Icon::Search, "rest")
    );
    out.push_str(&nav_item(
        Icon::Tasks,
        "Tasks",
        "selected",
        &[&key("G"), &key("T")],
        false,
    ));
    out.push_str(&nav_item(Icon::Entity, "Scenes", "rest", &[], false));
    out.push_str(&nav_item(Icon::Folder, "Assets", "rest", &[], false));
    out.push_str(&nav_item(Icon::Terminal, "Console", "rest", &[], false));
    out.push_str(&nav_item(Icon::Settings, "Settings", "rest", &[], false));
    out.push_str(
        "<div class=\"sp c-section_label s-rest\" style=\"margin-top:12px\">Scene layers</div>",
    );
    out.push_str(&nav_item(
        Icon::ChevronRight,
        "Gameplay",
        "rest",
        &[],
        false,
    ));
    out.push_str(&nav_item(
        Icon::ChevronRight,
        "Lighting",
        "hover",
        &[&icon(Icon::Lock)],
        true,
    ));
    out.push_str(&nav_item(Icon::ChevronRight, "Props", "rest", &[], false));
    out.push_str("</nav><div class=\"main\"><div class=\"m-head\"><span class=\"m-title\">Active tasks</span><span class=\"t-tert num\">45</span>");
    out.push_str("<div class=\"sp m-btn c-filter_chip s-rest live\" tabindex=\"0\">");
    out.push_str(&icon(Icon::Plus));
    out.push_str("Filter</div><div class=\"sp m-btn c-filter_chip s-selected live\" tabindex=\"0\"><span class=\"t-muted\">status</span> running ");
    out.push_str(&icon(Icon::Close));
    out.push_str("</div></div>");
    out.push_str(&group(Status::Running, "Running", 3, true));
    out.push_str(&task_row(
        "ATL-T-0231",
        Status::Running,
        "Import textures/props",
        "14 of 37 files &nbsp; 0:08",
        "rest",
        false,
    ));
    out.push_str(&task_row(
        "ATL-T-0232",
        Status::Running,
        "Bake lightmap: Harbor",
        "62% &nbsp; 1:41",
        "selected",
        false,
    ));
    out.push_str(&task_row(
        "ATL-T-0233",
        Status::Running,
        "Compile shaders (dx12)",
        "8 of 21 &nbsp; 0:14",
        "rest",
        false,
    ));
    out.push_str(&group(Status::Queued, "Queued", 4, true));
    out.push_str(&task_row(
        "ATL-T-0234",
        Status::Queued,
        "Generate mip chains: 212 textures",
        "waits for ATL-T-0231",
        "rest",
        false,
    ));
    out.push_str(&task_row(
        "ATL-T-0235",
        Status::Queued,
        "Pack assets for win-x64",
        "waits for ATL-T-0232",
        "rest",
        false,
    ));
    out.push_str(&group(Status::Failed, "Failed", 1, true));
    out.push_str(&task_row(
        "ATL-T-0228",
        Status::Failed,
        "Export win-x64",
        "ATL-EXPORT-0003 missing icon",
        "rest",
        true,
    ));
    out.push_str(&group(Status::Done, "Done", 37, false));
    out.push_str("</div></div></div>\n");
}

fn palette_row(i: Icon, name: &str, sub: &str, kind: &str, keys: &[&str], state: &str) -> String {
    let mut right = String::new();
    if keys.is_empty() {
        right.push_str(kind);
    } else {
        for k in keys {
            right.push_str(&key(k));
        }
    }
    format!(
        "<div class=\"sp m-prow c-palette_row s-{state} live\" tabindex=\"0\"><span class=\"tile\">{}</span><span>{name}</span><span class=\"subt\">{sub}</span><span class=\"kind\">{right}</span></div>",
        icon(i)
    )
}

#[expect(
    clippy::too_many_lines,
    reason = "one page section is easier to audit as one flat list of rows"
)]
fn palette_stage(out: &mut String, kind: ThemeKind) {
    w!(
        out,
        "<div class=\"stage pal-stage d-compact\" data-theme=\"{}\">",
        kind.name()
    );
    stage_head(out, kind, "Command palette");
    out.push_str("<div class=\"pal-back\">");
    out.push_str(&group(Status::Running, "Running", 3, true));
    out.push_str(&task_row(
        "ATL-T-0231",
        Status::Running,
        "Import textures/props",
        "14 of 37 files",
        "rest",
        false,
    ));
    out.push_str(&task_row(
        "ATL-T-0232",
        Status::Running,
        "Bake lightmap: Harbor",
        "62%",
        "rest",
        false,
    ));
    out.push_str(&group(Status::Queued, "Queued", 4, true));
    out.push_str(&task_row(
        "ATL-T-0234",
        Status::Queued,
        "Generate mip chains",
        "queued",
        "rest",
        false,
    ));
    out.push_str(&task_row(
        "ATL-T-0235",
        Status::Queued,
        "Pack assets for win-x64",
        "queued",
        "rest",
        false,
    ));
    out.push_str(
        "</div><div class=\"m-scrim\"><div class=\"sp m-palette c-command_palette s-rest\">",
    );
    w!(
        out,
        "<div class=\"sp m-pin c-palette_input s-rest\">{}<span class=\"ph\">Search commands, entities and assets</span><span class=\"end t-tert\">Ask {}</span></div><hr class=\"m-hr\">",
        icon(Icon::Search),
        key("Tab")
    );
    out.push_str(
        "<div class=\"sp m-sec c-section_label s-rest\">Suggestions</div><div class=\"m-plist\">",
    );
    out.push_str(&palette_row(
        Icon::Folder,
        "Open Scene...",
        "Project",
        "Command",
        &[],
        "selected",
    ));
    out.push_str(&palette_row(
        Icon::Entity,
        "Crane",
        "Gameplay",
        "Entity",
        &[],
        "rest",
    ));
    out.push_str(&palette_row(
        Icon::Image,
        "crate_wood_01",
        "textures/props",
        "Asset",
        &[],
        "rest",
    ));
    out.push_str(&palette_row(
        Icon::Terminal,
        "Toggle Console",
        "View",
        "Command",
        &[&key("Ctrl"), &key("J")],
        "rest",
    ));
    out.push_str("</div><div class=\"sp m-sec c-section_label s-rest\">Commands</div><div class=\"m-plist\">");
    out.push_str(&palette_row(
        Icon::Play,
        "Play in Editor",
        "Run",
        "Command",
        &[&key("F5")],
        "rest",
    ));
    out.push_str(&palette_row(
        Icon::Camera,
        "Frame Selected",
        "Viewport",
        "Command",
        &[&key("F")],
        "rest",
    ));
    w!(
        out,
        "</div><div class=\"m-pfoot\"><span class=\"t-tert\">Studio</span><span class=\"end\">Open {}<span class=\"sepv\"></span>Actions {}{}</span></div></div></div></div>\n",
        key("Enter"),
        key("Ctrl"),
        key("K")
    );
}

fn num_field(v: &str, axis: &str) -> String {
    format!("<div class=\"sp m-num c-number_field s-rest live {axis}\" tabindex=\"0\">{v}</div>")
}

fn prop(label: &str, vals: &[(&str, &str)], unit: &str, override_mark: bool) -> String {
    let mut fields = String::new();
    for (v, axis) in vals {
        fields.push_str(&num_field(v, axis));
    }
    let ovr = if override_mark { " ovr" } else { "" };
    format!(
        "<div class=\"m-prop{ovr} c-property_row s-rest sp live\" tabindex=\"0\"><span class=\"lab\">{label}</span><span class=\"m-vals\">{fields}<span class=\"unit mono\">{unit}</span></span></div>"
    )
}

fn tree_row(
    depth: u8,
    chev: Option<Icon>,
    i: Icon,
    name: &str,
    state: &str,
    right: &str,
) -> String {
    let indent = u32::from(depth) * 16;
    let chev = chev.map_or_else(|| "<span style=\"width:16px\"></span>".to_string(), icon);
    format!(
        "<div class=\"sp m-item c-tree_row s-{state} live\" tabindex=\"0\" style=\"padding-left:{}px\">{chev}{}<span class=\"grow\">{name}</span><span class=\"end t-tert mono\">{right}</span></div>",
        indent + 8,
        icon(i)
    )
}

#[expect(
    clippy::too_many_lines,
    reason = "one page section is easier to audit as one flat list of rows"
)]
fn inspector_stage(out: &mut String, kind: ThemeKind) {
    w!(
        out,
        "<div class=\"stage insp d-compact\" data-theme=\"{}\">",
        kind.name()
    );
    stage_head(out, kind, "Scene tabs, toolbar, hierarchy and inspector");
    out.push_str("<div class=\"strip\"><div class=\"sp m-tab c-tab s-selected live\" tabindex=\"0\">harbor.scene");
    out.push_str(&icon(Icon::Close));
    out.push_str(
        "</div><div class=\"sp m-tab c-tab s-rest live\" tabindex=\"0\">props.scene</div>",
    );
    out.push_str(&icon_button(Icon::Plus, "rest"));
    out.push_str("</div><div class=\"m-tools\">");
    for (i, s) in [
        (Icon::Select, "rest"),
        (Icon::Move, "selected"),
        (Icon::Rotate, "rest"),
        (Icon::Scale, "rest"),
    ] {
        out.push_str(&icon_button(i, s));
    }
    out.push_str("<span class=\"vsep\"></span>");
    out.push_str(&icon_button(Icon::Grid, "rest"));
    out.push_str(&icon_button(Icon::Camera, "rest"));
    out.push_str("<span class=\"end\">");
    out.push_str(&icon_button(Icon::Play, "rest"));
    out.push_str("</span></div><div class=\"studio\"><div class=\"pane\">");
    out.push_str("<div class=\"sp m-group c-group_header s-rest\"><span>Hierarchy</span><span class=\"end\">");
    out.push_str(&icon_button(Icon::More, "rest"));
    out.push_str("</span></div><div class=\"m-search\"><div class=\"sp c-search_field s-rest\">");
    out.push_str(&icon(Icon::Search));
    out.push_str("<span class=\"grow\">Search</span>");
    out.push_str(&key("/"));
    out.push_str("</div><div class=\"sp m-btn c-filter_chip s-rest live\" tabindex=\"0\">");
    out.push_str(&icon(Icon::Plus));
    out.push_str("Filter</div></div><div class=\"m-tree\">");
    out.push_str(&tree_row(
        0,
        Some(Icon::ChevronDown),
        Icon::Hierarchy,
        "Layer: Gameplay",
        "rest",
        "12",
    ));
    out.push_str(&tree_row(1, None, Icon::Entity, "Crane", "selected", ""));
    out.push_str(&tree_row(1, None, Icon::Camera, "Camera rig", "rest", ""));
    out.push_str(&tree_row(
        0,
        Some(Icon::ChevronRight),
        Icon::Hierarchy,
        "Layer: Lighting",
        "rest",
        "4",
    ));
    out.push_str(&tree_row(
        0,
        Some(Icon::ChevronDown),
        Icon::Hierarchy,
        "Layer: Props",
        "rest",
        "37",
    ));
    out.push_str(&tree_row(
        1,
        None,
        Icon::Entity,
        "crate_wood_01",
        "rest",
        "x3",
    ));
    out.push_str(&tree_row(
        1,
        None,
        Icon::Entity,
        "barrel_steel",
        "hover",
        "x2",
    ));
    out.push_str("</div></div><div class=\"pane\">");
    out.push_str("<div class=\"sp m-group c-group_header s-rest\"><span>Crane</span><span class=\"t-tert mono\">entity 0x2f9a</span><span class=\"end\">");
    out.push_str(&icon_button(Icon::Lock, "rest"));
    out.push_str("</span></div><div class=\"m-pad\">");
    out.push_str(
        "<div class=\"sp c-section_label s-rest\" style=\"padding-left:0\">Transform</div>",
    );
    out.push_str(&prop(
        "Position",
        &[("0.00", "ax-x"), ("1.80", "ax-y"), ("-4.25", "ax-z")],
        "m",
        false,
    ));
    out.push_str(&prop(
        "Rotation",
        &[("0.0", "ax-x"), ("90.0", "ax-y"), ("0.0", "ax-z")],
        "deg",
        false,
    ));
    out.push_str(&prop(
        "Scale",
        &[("1.00", "ax-x"), ("1.00", "ax-y"), ("1.00", "ax-z")],
        "",
        false,
    ));
    out.push_str("<div class=\"sp c-section_label s-rest\" style=\"padding-left:0;margin-top:8px\">CharacterBody</div>");
    out.push_str(&prop("Mass", &[("72.0", "")], "kg", true));
    out.push_str(&prop("Step height", &[("0.35", "")], "m", false));
    out.push_str(&prop("Layers", &[("Mixed", "")], "", false));
    out.push_str("<div style=\"margin-top:8px\">");
    out.push_str(&button(
        "button_secondary",
        "Add component",
        Some(Icon::Plus),
    ));
    out.push_str("</div></div></div></div>");
    w!(
        out,
        "<div class=\"sp m-status c-status_bar s-rest\"><span>harbor.scene</span><span>1 selected</span><span>Edit</span><span class=\"end\"><span>2.9 ms</span><span>412 MB</span><span>{} 1 task</span></span></div></div>\n",
        ring(Status::Running)
    );
}

/// The three showcase sections: tasks, palette and inspector, each in all three themes.
pub(crate) fn showcase(out: &mut String) {
    out.push_str("<section id=\"showcase\"><h2>Studio</h2><p class=\"sub\">The same panels in the three built-in themes. Everything on this page is resolved from the style library: colour roles, sizes, radius, type and states. Hover and tab to the rows to see the states.</p><div id=\"tasks\"><h3>Task centre: sidebar and grouped list</h3>");
    for kind in ThemeKind::ALL {
        tasks_window(out, kind);
    }
    out.push_str("</div><div id=\"palette\"><h3>Command palette</h3><div class=\"two\">");
    for kind in ThemeKind::ALL {
        palette_stage(out, kind);
    }
    out.push_str("</div></div><div id=\"inspector\"><h3>Hierarchy and inspector</h3>");
    for kind in ThemeKind::ALL {
        inspector_stage(out, kind);
    }
    out.push_str("</div></section>\n");
}
