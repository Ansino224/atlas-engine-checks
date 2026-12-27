//! A script's exported fields in the inspector (IN-2, inspector-scripts sections 5 and 6): the rows
//! of an `AngelScript` and of a Lua behaviour are the same for the same fields; only what a person
//! sets is stored; an edit and a reset are one undo step each; what no field takes is told, never
//! dropped; and the keyboard reaches every control.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use atlas_platform::{ButtonState, Key as PKey, MouseButton, PlatformEvent};
use atlas_reflect::Value;
use atlas_ui::{LocalKey, UiNode};
use atlas_ui_style::component::StateFlags;

use crate::panels::inspector::{self, Mode, Row, RowKind};
use crate::project::{obj, text, Project};
use crate::session::{Session, ThemeChoice};
use crate::strings::Lang;
use crate::studio_support::{components, options, Folder, Rig, CTRL, SHIFT};

/// A deadline that only ends a hang of the background read.
const HANG: Duration = Duration::from_mins(10);

const MOVER: &str = "/// Metres per second.
[export, range(0, 20), step(0.1), unit(\"m/s\"), group(\"Movement\")]
double speed = 2.0;

/// How many jumps before landing.
[export, range(1, 1000)]
int64 jumps = 2;

[export, group(\"\")] bool grounded = true;
[export, hidden] int64 seen = 0;
[export, advanced, was(\"debug\")] bool debug_draw = false;

[behaviour]
void tick(LocalTransform& t) { t.translation.z += speed * dt(); }
";

const GLIDE: &str = "access = { writes = { 'LocalTransform' } }
--- Metres per second.
---@range 0 20
---@step 0.1
---@unit m/s
---@group Movement
export.speed = 2.0

--- How many jumps before landing.
---@range 1 1000
export.jumps = 2

---@group
export.grounded = true
---@hidden
export.seen = 0
---@advanced
---@was debug
export.debug_draw = false

---@behaviour
function tick(e) end
";

const RUNNER: &str = "#! atlas script 1

component Runner:
    ## Metres per second.
    @range(0, 20) @step(0.1) @unit(\"m/s\") @group(\"Movement\")
    export var speed = 2.0

    ## How many jumps before landing.
    @range(1, 1000)
    export var jumps = 2

    @group(\"\")
    export var grounded = true
    @hidden
    export var seen = 0
    @advanced @was(\"debug\")
    export var debug_draw = false
    var private = speed

    on tick:
        entity.position.z += speed * dt
";

const NAMED: &str = "access = { writes = { 'LocalTransform' } }
export.tag = 'red'
---@behaviour
function tick(e) end
";

const SCENE: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_first\", name: \"One\", Mover: {
      speed: 3.0, // mine
      jumps: 4,
    } },
    { id: \"ent_second\", name: \"Two\", Mover: {} },
    { id: \"ent_glide\", name: \"Three\", Glide: { speed: 3.0, jumps: 4 } },
    { id: \"ent_named\", name: \"Four\", Named: {} },
    { id: \"ent_stale\", name: \"Five\", Mover: { speed: \"fast\", debug: true, gone: 1.5 } },
    { id: \"ent_plain\", name: \"Six\" },
  ],
}
";

fn rig_of(test: &str, lang: Lang, files: &[(&str, &str)]) -> Rig {
    rig_in(test, lang, SCENE, files)
}

fn rig_in(test: &str, lang: Lang, scene: &str, files: &[(&str, &str)]) -> Rig {
    let dir = Folder::project(test, scene);
    std::fs::create_dir_all(dir.path().join("scripts")).unwrap();
    for (file, text) in files {
        std::fs::write(dir.path().join("scripts").join(file), text).unwrap();
    }
    let size = options((1280, 860), lang, ThemeChoice::Dark);
    let mut s = Session::studio(crate::tests::bridge(), &size);
    s.app_mut().set_components(components());
    s.app_mut().open(dir.path()).unwrap();
    let mut r = Rig { s, dir };
    r.settle();
    r
}

const FILES: [(&str, &str); 4] = [
    ("Mover.as", MOVER),
    ("Glide.lua", GLIDE),
    ("Named.lua", NAMED),
    ("system.as", "void tick(LocalTransform& t) {}"),
];

fn rig(test: &str) -> Rig {
    rig_of(test, Lang::En, &FILES)
}

/// The node at `path` under the grid of the inspector.
fn at(r: &Rig, path: &[&str]) -> Option<UiNode> {
    let full: Vec<&str> = [inspector::GRID].iter().chain(path).copied().collect();
    r.under(r.panel(inspector::ID)?, &full)
}

fn node(r: &Rig, path: &[&str]) -> UiNode {
    at(r, path).unwrap_or_else(|| panic!("no node {path:?}"))
}

fn said(r: &Rig, path: &[&str]) -> String {
    r.tree().text(node(r, path)).unwrap_or_default().to_owned()
}

fn rows(r: &Rig, mode: Mode) -> Vec<Row> {
    let shared = r.studio().shared();
    let p = shared.project.as_ref().unwrap();
    let id = shared.selection.primary().unwrap();
    let e = p.scene().unwrap().entity(id).unwrap();
    inspector::rows(e, p.components(), &BTreeSet::new(), mode)
}

fn keys(r: &Rig, mode: Mode) -> Vec<String> {
    let inside = |row: &Row| row.component.is_some();
    let rows = rows(r, mode).into_iter().filter(inside);
    rows.map(|row| row.key).collect()
}

fn complete(r: &mut Rig) {
    let insp = r.panel(inspector::ID).unwrap();
    let path = [inspector::HEAD, inspector::MODE, inspector::COMPLETE];
    let button = r.under(insp, &path).unwrap();
    r.click_node(button, &[]);
}

/// The entity `id` in the scene's text.
fn line(r: &Rig, id: &str) -> String {
    let text = r.scene_text();
    let mut rows = text.split("{ id: ");
    rows.find(|row| row.contains(id))
        .unwrap_or_default()
        .to_owned()
}

fn undo(r: &mut Rig) {
    let shared = r.s.app_mut().shared_mut();
    let done = shared.project.as_mut().map(Project::undo);
    assert!(matches!(done, Some(Ok(true))), "{done:?}");
    shared.changed = true;
    r.settle();
}

/// The one value the stored fields of the rows give each script.
#[test]
fn script_component_shows_its_fields_in_order() {
    let mut r = rig("script_rows_order");
    r.click_row("ent_first", &[]);
    let simple = [
        "c:Mover",
        "g:Mover.Movement",
        "f:Mover.speed",
        "f:Mover.jumps",
        "f:Mover.grounded",
    ];
    assert_eq!(keys(&r, Mode::Simple), simple);
    for key in simple {
        assert!(at(&r, &[key]).is_some(), "{key} is drawn");
    }
    let tops: Vec<f32> = simple
        .iter()
        .map(|key| r.tree().layout_abs_rect(node(&r, &[key])).unwrap().y)
        .collect();
    assert!(tops.is_sorted_by(|a, b| a < b), "{tops:?}");
    assert_eq!(said(&r, &["c:Mover", "title"]), "Mover");
    assert_eq!(said(&r, &["c:Mover", "icon"]), "script");
    assert_eq!(said(&r, &["c:Mover", inspector::TAG]), "AS");
    assert_eq!(said(&r, &["g:Mover.Movement", "band", "title"]), "Movement");
    assert_eq!(said(&r, &["f:Mover.speed", "label"]), "Speed");
    let shown = said(&r, &["f:Mover.speed", "f:Mover.speed", "value"]);
    assert_eq!(shown, "3", "the stored value");
    assert_eq!(said(&r, &["f:Mover.speed", inspector::UNIT]), "m/s");
    // What the scene does not set shows the default of the script.
    r.click_row("ent_second", &[]);
    let shown = said(&r, &["f:Mover.speed", "f:Mover.speed", "value"]);
    assert_eq!(shown, "2");
}

/// The rows of the languages differ in the names of the component and the tag alone.
#[test]
fn every_language_gives_the_same_rows() {
    let files = [&FILES[..], &[("units.ats", RUNNER)]].concat();
    let run =
        "    { id: \"ent_runner\", name: \"Seven\", Runner: { speed: 3.0, jumps: 4 } },\n  ],";
    let scene = SCENE.replace("  ],", run);
    let mut r = rig_in("script_rows_same", Lang::En, &scene, &files);
    let mut all = Vec::new();
    for (id, name) in [
        ("ent_first", "Mover"),
        ("ent_glide", "Glide"),
        ("ent_runner", "Runner"),
    ] {
        r.click_row(id, &[]);
        let rows = rows(&r, Mode::Complete);
        let same = |row: &Row| format!("{row:?}").replace(name, "It");
        let fields = rows
            .iter()
            .filter(|row| row.field.is_some() || row.key.starts_with("g:"));
        all.push(fields.map(same).collect::<Vec<_>>());
    }
    assert_eq!(all[0].len(), 5);
    assert_eq!(all[0], all[1]);
    assert_eq!(all[0], all[2]);
    assert_eq!(said(&r, &["c:Runner", inspector::TAG]), "ATS");
}

#[test]
fn field_range_gives_a_slider() {
    let mut r = rig("script_rows_slider");
    r.click_row("ent_first", &[]);
    assert!(at(&r, &["f:Mover.speed", inspector::SLIDER]).is_some());
    assert!(at(&r, &["f:Mover.jumps", inspector::SLIDER]).is_none());
    let up = node(&r, &["f:Mover.jumps", inspector::STEP_UP]);
    r.click_node(up, &[]);
    let line = line(&r, "ent_first");
    assert!(line.contains("jumps: 5"), "{line}");
}

#[test]
fn doc_comment_is_the_label_tooltip() {
    let mut r = rig("script_rows_tip");
    r.click_row("ent_first", &[]);
    let tip = |r: &mut Rig, key: &str| {
        let (x, y) = r.centre(node(r, &[key, "label"]));
        let (x, y) = (f64::from(x), f64::from(y));
        r.events(&[PlatformEvent::MouseMove { x, y }]);
        // The delay of a tooltip, on the clock of the frames.
        for _ in 0..60 {
            r.settle();
        }
        let label = r.s.node(&["studio", crate::chrome::TIPS, "text"]).unwrap();
        r.tree().text(label).unwrap_or_default().to_owned()
    };
    assert_eq!(
        tip(&mut r, "f:Mover.speed"),
        "Metres per second.\nf64 \u{b7} default 2"
    );
    assert_eq!(tip(&mut r, "f:Mover.grounded"), "bool \u{b7} default true");
}

#[test]
fn advanced_field_only_in_complete_mode() {
    let mut r = rig("script_rows_advanced");
    r.click_row("ent_first", &[]);
    assert!(at(&r, &["f:Mover.debug_draw"]).is_none());
    complete(&mut r);
    assert!(at(&r, &["f:Mover.debug_draw"]).is_some());
    assert!(at(&r, &["f:Mover.seen"]).is_none(), "hidden in both");
}

/// A click on the box writes the flag; one undo takes it back with the rest as it was.
#[test]
fn an_edit_is_one_undo_step_and_stores_only_itself() {
    let mut r = rig("script_rows_edit");
    let before = r.scene_text();
    r.click_row("ent_second", &[]);
    let check = node(&r, &["f:Mover.grounded", "check"]);
    r.click_node(check, &[]);
    let line_now = line(&r, "ent_second");
    assert!(
        line_now.contains("Mover: { grounded: false }"),
        "{line_now}"
    );
    undo(&mut r);
    assert_eq!(r.scene_text(), before);
}

#[test]
fn a_text_field_edits_as_text() {
    let mut r = rig("script_rows_text");
    r.click_row("ent_named", &[]);
    let field = node(&r, &["f:Named.tag", "f:Named.tag"]);
    let shown = r.studio().fields_text_for_tests(r.tree(), field);
    assert_eq!(shown.as_deref(), Some("red"));
    r.click_node(field, &[]);
    r.key(PKey::Char('A'), &[CTRL]);
    r.type_text("12");
    r.key(PKey::Enter, &[]);
    let line = line(&r, "ent_named");
    assert!(line.contains("Named: { tag: \"12\" }"), "{line}");
}

/// Reset takes the stored value out, one undo step, and leaves the comments of the others.
#[test]
fn reset_removes_the_stored_value() {
    let mut r = rig("script_rows_reset");
    let before = r.scene_text();
    r.click_row("ent_first", &[]);
    let reset = node(&r, &["f:Mover.jumps", inspector::FIELD_RESET]);
    r.click_node(reset, &[]);
    let now = line(&r, "ent_first");
    assert!(now.contains("speed: 3.0, // mine"), "{now}");
    assert!(!now.contains("jumps"), "{now}");
    let shown = said(&r, &["f:Mover.jumps", "f:Mover.jumps", "value"]);
    assert_eq!(shown, "2", "the default of the script");
    let gone = at(&r, &["f:Mover.jumps", inspector::FIELD_RESET]);
    assert!(gone.is_none(), "nothing is left to reset");
    undo(&mut r);
    assert_eq!(r.scene_text(), before);
}

/// Every field of the component, over two entities, one undo step; a value no field takes stays.
#[test]
fn reset_of_a_component_takes_out_the_values_of_its_fields() {
    let mut r = rig("script_rows_reset_all");
    let before = r.scene_text();
    r.click_row("ent_first", &[]);
    r.click_row("ent_stale", &[CTRL]);
    let args = [("id", text("ent_stale")), ("component", text("Mover"))];
    let shared = r.s.app_mut().shared_mut();
    shared.run(inspector::RESET, obj(&args)).unwrap();
    r.settle();
    let first = line(&r, "ent_first");
    assert!(first.contains("Mover: {"), "{first}");
    assert!(
        !first.contains("speed") && !first.contains("jumps"),
        "{first}"
    );
    let stale = line(&r, "ent_stale");
    assert!(stale.contains("gone: 1.5"), "{stale}");
    assert!(
        !stale.contains("speed") && !stale.contains("debug"),
        "{stale}"
    );
    undo(&mut r);
    assert_eq!(r.scene_text(), before);
}

/// Only what is set is stored, so a new default in the code reaches the others at once.
#[test]
fn new_default_reaches_unset_entities() {
    let mut r = rig("script_rows_default");
    r.click_row("ent_second", &[]);
    save(&r, "Mover.as", &MOVER.replace("speed = 2.0", "speed = 7.5"));
    wait(&mut r, |r| said_or_none(r, "f:Mover.speed") == "7.5");
    r.click_row("ent_first", &[]);
    assert_eq!(said_or_none(&r, "f:Mover.speed"), "3");
    assert!(!r.studio().shared().project.as_ref().unwrap().is_dirty());
}

fn said_or_none(r: &Rig, key: &str) -> String {
    at(r, &[key, key, "value"]).map_or_else(String::new, |n| {
        r.tree().text(n).unwrap_or_default().to_owned()
    })
}

fn save(r: &Rig, file: &str, text: &str) {
    std::fs::write(r.dir.path().join("scripts").join(file), text).unwrap();
}

/// Frames until `there`: the folder is looked at with the clock of the frames.
fn wait(r: &mut Rig, there: impl Fn(&Rig) -> bool) {
    let start = Instant::now();
    while !there(r) {
        assert!(start.elapsed() < HANG, "it never came");
        r.settle();
        std::thread::yield_now();
    }
}

#[test]
fn changed_script_updates_rows_and_keeps_focus() {
    let mut r = rig("script_rows_change");
    r.click_row("ent_named", &[]);
    let field = node(&r, &["f:Named.tag", "f:Named.tag"]);
    r.click_node(field, &[]);
    r.type_text("half");
    let more = format!("{NAMED}\nexport.power = 1.5\n");
    save(&r, "Named.lua", &more);
    wait(&mut r, |r| at(r, &["f:Named.power"]).is_some());
    r.type_text(" typed");
    r.key(PKey::Enter, &[]);
    let now = line(&r, "ent_named");
    assert!(now.contains("half typed"), "{now}");
}

/// The read is work of a thread when a window waits, and the frames go on while it runs.
#[test]
fn the_scripts_are_read_off_the_frame() {
    let mut r = rig("script_rows_thread");
    let shared = r.s.app_mut().shared_mut();
    shared.wake = Some(crate::wake::Wake::new(|| {}));
    crate::scripts::again(shared);
    r.s.frame(&[], crate::studio_support::FRAME);
    let by = r.studio().shared().scripts.read_by();
    wait(&mut r, |r| r.studio().shared().scripts.read_by() != by);
    let by = r.studio().shared().scripts.read_by();
    assert!(by.is_some_and(|id| id != std::thread::current().id()));
    r.click_row("ent_first", &[]);
    assert!(at(&r, &["f:Mover.speed"]).is_some());
}

#[test]
fn add_menu_lists_behaviour_scripts_only() {
    let mut r = rig("script_rows_add");
    r.click_row("ent_plain", &[]);
    let add = node(&r, &["r:add", "add"]);
    r.click_node(add, &[]);
    r.type_text("mov");
    let insp = r.panel(inspector::ID).unwrap();
    let list = [inspector::ADD_MENU, inspector::ADD_BOX, inspector::ADD_LIST];
    let item = |r: &Rig, name: &str| {
        let path: Vec<&str> = list.iter().copied().chain([name]).collect();
        r.under(insp, &path)
    };
    assert!(item(&r, "Mover").is_some());
    assert!(item(&r, "Glide").is_none(), "the search leaves it out");
    r.key(PKey::Enter, &[]);
    let now = line(&r, "ent_plain");
    assert!(now.contains("Mover: {}"), "nothing of it is stored: {now}");
    let types = r.studio().shared().project.as_ref().unwrap().components();
    let names: Vec<&str> = types.script_names().collect();
    assert_eq!(names, ["Glide", "Mover", "Named"], "a system is none");
}

/// What no field takes: a value of another kind keeps its row, one of no field shows in Complete;
/// both have the code of the run as a link to the console line.
#[test]
fn a_value_no_field_takes_is_told() {
    let mut r = rig("script_rows_unused");
    r.click_row("ent_stale", &[]);
    assert_eq!(said(&r, &["f:Mover.speed", "value"]), "fast");
    assert!(at(&r, &["f:Mover.gone"]).is_none(), "not in Simple");
    let link = node(&r, &["h:f:Mover.speed", inspector::LINK]);
    assert_eq!(r.tree().text(link), Some("ATL-PROJECT-0060"));
    r.click_node(link, &[]);
    let told = r.studio().shared().diagnostics.last().cloned().unwrap();
    assert_eq!(told.code, "ATL-PROJECT-0060");
    assert!(told.message.contains("Mover.speed"), "{}", told.message);
    complete(&mut r);
    assert_eq!(said(&r, &["f:Mover.gone", "value"]), "1.5");
    assert!(at(&r, &["h:f:Mover.gone", inspector::LINK]).is_some());
    let fine = at(&r, &["h:f:Mover.debug_draw"]);
    assert!(fine.is_none(), "its earlier name gives it its value");
    // Reset is the way out of both.
    for (key, name) in [("f:Mover.gone", "gone"), ("f:Mover.speed", "speed")] {
        let reset = node(&r, &[key, inspector::FIELD_RESET]);
        r.click_node(reset, &[]);
        let now = line(&r, "ent_stale");
        assert!(!now.contains(name), "{now}");
    }
    assert_eq!(said_or_none(&r, "f:Mover.speed"), "2");
}

/// A value under an earlier name moves to the field's name when it is edited, in the same step.
#[test]
fn an_edit_of_a_renamed_field_leaves_no_old_value() {
    let mut r = rig("script_rows_renamed");
    let before = r.scene_text();
    r.click_row("ent_stale", &[]);
    complete(&mut r);
    let check = node(&r, &["f:Mover.debug_draw", "check"]);
    r.click_node(check, &[]);
    let now = line(&r, "ent_stale");
    assert!(now.contains("debug_draw: false"), "{now}");
    assert!(!now.contains("debug: true"), "{now}");
    undo(&mut r);
    assert_eq!(r.scene_text(), before);
}

#[test]
fn an_edit_sets_every_selected_carrier() {
    let mut r = rig("script_rows_multi");
    let before = r.scene_text();
    r.click_row("ent_first", &[]);
    r.click_row("ent_second", &[CTRL]);
    r.click_row("ent_stale", &[CTRL]);
    let number = ["f:Mover.speed", "f:Mover.speed"];
    assert_eq!(
        said(&r, &["f:Mover.speed", "value"]),
        "fast",
        "the last one"
    );
    r.click_row("ent_first", &[]);
    r.click_row("ent_second", &[CTRL]);
    let mixed = said(&r, &[number[0], number[1], "value"]);
    assert_eq!(mixed, "\u{2014}");
    r.click_node(node(&r, &number), &[]);
    r.type_text("9");
    r.key(PKey::Enter, &[]);
    for id in ["ent_first", "ent_second"] {
        let now = line(&r, id);
        assert!(now.contains("speed: 9.0"), "{now}");
    }
    undo(&mut r);
    assert_eq!(r.scene_text(), before);
}

/// A script that stops loading keeps its rows and says why; one that never loaded shows what the
/// scene holds, never nothing.
#[test]
fn a_script_that_does_not_load_says_so() {
    let mut r = rig("script_rows_failed");
    r.click_row("ent_first", &[]);
    save(&r, "Mover.as", "[behaviour] void tick(");
    wait(&mut r, |r| at(r, &["h:c:Mover", inspector::LINK]).is_some());
    assert_eq!(said_or_none(&r, "f:Mover.speed"), "3", "the last good list");
    let code = said(&r, &["h:c:Mover", inspector::LINK]);
    assert!(code.starts_with("ATL-LANG-"), "{code}");
    let lines = &r.studio().shared().diagnostics;
    assert_eq!(lines.iter().filter(|d| d.code == code).count(), 1);

    let files = [("Mover.as", "[behaviour] void tick(")];
    let mut r = rig_of("script_rows_never", Lang::En, &files);
    r.click_row("ent_first", &[]);
    assert!(at(&r, &["h:c:Mover", inspector::LINK]).is_some());
    assert_eq!(said(&r, &["f:Mover.speed", "value"]), "3");
    assert_eq!(said(&r, &["f:Mover.jumps", "value"]), "4");
}

/// The list itself cannot be read: the rows stay as they were and the console says it once.
#[test]
fn a_list_that_cannot_be_read_keeps_the_rows() {
    let mut r = rig("script_rows_list");
    r.click_row("ent_first", &[]);
    let settings = "//! atlas settings 1\n{ scripts: { files: 3 } }\n";
    std::fs::write(r.dir.path().join("settings.atl"), settings).unwrap();
    let told = |r: &Rig| {
        let lines = &r.studio().shared().diagnostics;
        lines
            .iter()
            .filter(|d| d.code == "ATL-PROJECT-0026")
            .count()
    };
    wait(&mut r, |r| told(r) > 0);
    r.settle();
    assert_eq!(told(&r), 1);
    assert_eq!(said_or_none(&r, "f:Mover.speed"), "3");
}

/// Moves the focus with `Tab` until the node `path` has it.
fn tab_to(r: &mut Rig, path: &[&str]) {
    for _ in 0..80 {
        let has = |f: StateFlags| f.contains(StateFlags::FOCUSED);
        if at(r, path).and_then(|n| r.tree().flags(n)).is_some_and(has) {
            return;
        }
        r.key(PKey::Tab, &[]);
    }
    panic!("the keyboard never reaches {path:?}");
}

#[test]
fn the_keyboard_reaches_every_new_control() {
    let mut r = rig("script_rows_keys");
    r.click_row("ent_first", &[]);
    let filter = [inspector::HEAD, inspector::FILTER];
    let filter = r.under(r.panel(inspector::ID).unwrap(), &filter).unwrap();
    r.click_node(filter, &[]);
    // A group folds and opens.
    tab_to(&mut r, &["g:Mover.Movement"]);
    r.key(PKey::Enter, &[]);
    assert!(at(&r, &["f:Mover.speed"]).is_none(), "folded");
    assert!(at(&r, &["f:Mover.grounded"]).is_some(), "not of the group");
    r.key(PKey::Space, &[]);
    assert!(at(&r, &["f:Mover.speed"]).is_some());
    // The reset button is drawn while the keyboard is on it, and works.
    let reset = ["f:Mover.jumps", inspector::FIELD_RESET];
    tab_to(&mut r, &reset);
    assert_eq!(said(&r, &[reset[0], reset[1], "icon"]), "reset");
    r.key(PKey::Enter, &[]);
    let now = line(&r, "ent_first");
    assert!(!now.contains("jumps"), "{now}");
    // The chord resets the field the keyboard is in.
    let number = node(&r, &["f:Mover.speed", "f:Mover.speed"]);
    r.click_node(number, &[]);
    r.key(PKey::Escape, &[]);
    r.key(PKey::Backspace, &[CTRL, SHIFT]);
    let now = line(&r, "ent_first");
    assert!(now.contains("Mover: {") && !now.contains("speed"), "{now}");
}

/// The mark of a stored value shows under the pointer alone, and its place is kept.
#[test]
fn the_reset_of_a_stored_value_shows_on_hover() {
    let mut r = rig("script_rows_hover");
    r.click_row("ent_first", &[]);
    let icon = ["f:Mover.jumps", inspector::FIELD_RESET, "icon"];
    assert_eq!(said(&r, &icon), "");
    let label = node(&r, &["f:Mover.jumps", "label"]);
    let number = ["f:Mover.jumps", "f:Mover.jumps"];
    let before = r.tree().layout_abs_rect(node(&r, &number)).unwrap();
    let (x, y) = r.centre(label);
    let (x, y) = (f64::from(x), f64::from(y));
    r.events(&[PlatformEvent::MouseMove { x, y }]);
    assert_eq!(said(&r, &icon), "reset");
    let after = r.tree().layout_abs_rect(node(&r, &number)).unwrap();
    assert_eq!((before.x, before.w), (after.x, after.w));
}

#[test]
fn the_filter_finds_a_field_and_a_group() {
    let mut r = rig("script_rows_filter");
    r.click_row("ent_first", &[]);
    let filter = [inspector::HEAD, inspector::FILTER];
    let filter = r.under(r.panel(inspector::ID).unwrap(), &filter).unwrap();
    r.click_node(filter, &[]);
    let shown = |r: &Rig| -> Vec<String> {
        let all = keys(r, Mode::Simple);
        all.into_iter().filter(|k| at(r, &[k]).is_some()).collect()
    };
    r.type_text("jump");
    let one = ["c:Mover", "g:Mover.Movement", "f:Mover.jumps"];
    assert_eq!(shown(&r), one);
    r.key(PKey::Char('A'), &[CTRL]);
    r.type_text("movement");
    let group = [
        "c:Mover",
        "g:Mover.Movement",
        "f:Mover.speed",
        "f:Mover.jumps",
    ];
    assert_eq!(shown(&r), group);
}

/// Copy takes what the row shows, stored or not; Paste refuses what no field takes.
#[test]
fn a_field_copies_the_value_it_shows() {
    let mut r = rig("script_rows_copy");
    r.click_row("ent_second", &[]);
    let run = |r: &mut Rig, id: &str, entity: &str, text_of: Option<&str>| {
        let mut args = vec![
            ("id", text(entity)),
            ("component", text("Mover")),
            ("field", text("speed")),
        ];
        args.extend(text_of.map(|t| ("text", text(t))));
        let shared = r.s.app_mut().shared_mut();
        shared.run(id, obj(&args)).unwrap();
        r.settle();
    };
    run(&mut r, inspector::COPY, "ent_second", None);
    let copied = r.s.app_mut().clipboard_for_tests().unwrap();
    let clip = inspector::read_clip(&copied).unwrap();
    assert_eq!(clip.fields, [("speed".to_owned(), Value::Float(2.0))]);
    r.click_row("ent_first", &[]);
    run(&mut r, inspector::PASTE, "ent_first", Some(&copied));
    assert!(line(&r, "ent_first").contains("speed: 2.0"));
    let before = r.scene_text();
    let wrong = "//! atlas component 1\n{ Mover: { speed: true } }\n";
    run(&mut r, inspector::PASTE, "ent_first", Some(wrong));
    assert_eq!(r.scene_text(), before);
}

#[test]
fn a_right_click_opens_the_menu_of_a_field() {
    let mut r = rig("script_rows_menu");
    r.click_row("ent_second", &[]);
    let enabled = |r: &Rig| {
        let menu = [inspector::ROW_MENU, "reset"];
        let item = r.under(r.panel(inspector::ID).unwrap(), &menu).unwrap();
        let flags = r.tree().flags(item).unwrap();
        !flags.contains(StateFlags::DISABLED)
    };
    let right = |r: &mut Rig| {
        let (x, y) = r.centre(node(r, &["f:Mover.speed", "label"]));
        let button = MouseButton::Right;
        let press = |state| PlatformEvent::MouseButton { button, state };
        r.events(&[
            PlatformEvent::MouseMove {
                x: f64::from(x),
                y: f64::from(y),
            },
            press(ButtonState::Pressed),
            press(ButtonState::Released),
        ]);
    };
    right(&mut r);
    assert!(!enabled(&r), "nothing is stored");
    r.key(PKey::Escape, &[]);
    r.click_row("ent_first", &[]);
    right(&mut r);
    assert!(enabled(&r));
}

#[test]
fn script_keys_exist_in_both_catalogues() {
    for key in [
        "inspector.script.section",
        "inspector.script.unused",
        "inspector.script.no_fit",
        "inspector.script.failed",
        "inspector.field.default",
    ] {
        assert!(crate::strings::KEYS.contains(&key), "{key}");
        for table in crate::strings::CATALOGUES {
            assert!(table.contains(&format!("{{ key: \"{key}\"")), "{key}");
        }
    }
}

/// A script's own names are its author's words: they are not looked up in the catalogue.
#[test]
fn the_names_of_a_script_are_not_translated() {
    let mut r = rig_of("script_rows_words", Lang::Es, &FILES);
    r.click_row("ent_first", &[]);
    assert_eq!(said(&r, &["f:Mover.speed", "label"]), "Speed");
}

#[test]
fn the_rows_match_their_goldens() {
    for (lang, tag) in [(Lang::En, "en"), (Lang::Es, "es")] {
        let mut r = rig_of(&format!("script_rows_golden_{tag}"), lang, &FILES);
        r.click_row("ent_first", &[]);
        let label = node(&r, &["f:Mover.speed", "label"]);
        let (x, y) = r.centre(label);
        let (x, y) = (f64::from(x), f64::from(y));
        r.events(&[PlatformEvent::MouseMove { x, y }]);
        crate::tests::golden(&format!("inspector_script_fields_{tag}_dark"), &r.s.png());
    }
}

/// The names of the rows of one component are different, whatever its groups are called.
#[test]
fn a_group_that_comes_back_has_a_row_of_its_own() {
    let again = "[export, group(\"A\")] int a = 1;
[export, group(\"B\")] int b = 1;
[export, group(\"A\")] int c = 1;
[behaviour] void tick(LocalTransform& t) {}
";
    let mut r = rig_of("script_rows_again", Lang::En, &[("Mover.as", again)]);
    r.click_row("ent_second", &[]);
    let rows = rows(&r, Mode::Simple);
    let unique: BTreeSet<LocalKey> = rows.iter().map(|r| LocalKey::named(&r.key)).collect();
    assert_eq!(unique.len(), rows.len());
    let kinds = |r: &Row| matches!(r.kind, RowKind::Group { .. });
    assert_eq!(rows.iter().filter(|r| kinds(r)).count(), 3);
}

/// The components of a project's own crate are known to its own program alone: a script the
/// Studio cannot load for that is not called broken.
#[test]
fn a_project_with_its_own_crate_blames_no_script() {
    let custom = "[export] int a = 1;\n[behaviour] void tick(Custom& c) {}\n";
    let files = [("Custom.as", custom), ("Mover.as", MOVER)];
    let mut r = rig_of("script_rows_native", Lang::En, &files);
    let failed = |r: &Rig| {
        let types = r.studio().shared().project.as_ref().unwrap().components();
        types.script("Custom").is_some()
    };
    assert!(failed(&r), "without a crate it is broken");
    let manifest = "[package]\nname = \"own\"\nversion = \"0.1.0\"\n";
    std::fs::write(r.dir.path().join("Cargo.toml"), manifest).unwrap();
    crate::scripts::again(r.s.app_mut().shared_mut());
    r.settle();
    assert!(!failed(&r));
    r.click_row("ent_first", &[]);
    assert!(at(&r, &["f:Mover.speed"]).is_some(), "the others are read");
}

/// A read of a project that closed while it ran is not of the open one.
#[test]
fn a_read_of_another_project_is_dropped() {
    let mut r = rig("script_rows_closed");
    let other = Folder::project("script_rows_closed_other", SCENE);
    let shared = r.s.app_mut().shared_mut();
    shared.wake = Some(crate::wake::Wake::new(|| {}));
    crate::scripts::again(shared);
    r.s.frame(&[], crate::studio_support::FRAME);
    r.s.app_mut().open(other.path()).unwrap();
    let by = r.studio().shared().scripts.read_by();
    while r.studio().shared().scripts.read_by() == by {
        r.s.frame(&[], crate::studio_support::FRAME);
        std::thread::yield_now();
    }
    let types = r.studio().shared().project.as_ref().unwrap().components();
    assert!(!types.has_scripts());
}

/// The mark goes with the pointer, and stays while it moves from one part of the row to another.
#[test]
fn the_reset_goes_when_the_pointer_leaves_the_row() {
    let mut r = rig("script_rows_leave");
    r.click_row("ent_first", &[]);
    let icon = ["f:Mover.jumps", inspector::FIELD_RESET, "icon"];
    let over = |r: &mut Rig, x: f32, y: f32| {
        let (x, y) = (f64::from(x), f64::from(y));
        r.events(&[PlatformEvent::MouseMove { x, y }]);
    };
    let row = r
        .tree()
        .layout_abs_rect(node(&r, &["f:Mover.jumps"]))
        .unwrap();
    let number = node(&r, &["f:Mover.jumps", "f:Mover.jumps"]);
    let (x, y) = r.centre(number);
    over(&mut r, x, y);
    assert_eq!(said(&r, &icon), "reset");
    // The padding of the row, which is no part of it.
    over(&mut r, row.x + 1.0, y);
    assert_eq!(said(&r, &icon), "reset");
    over(&mut r, row.x + 1.0, row.y + row.h * 4.0);
    assert_eq!(said(&r, &icon), "");
}
