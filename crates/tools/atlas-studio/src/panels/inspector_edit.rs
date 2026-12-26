//! What the inspector does with input: drags, the wheel and the arrows on numbers, typing, the
//! dropdowns, check boxes, the add and remove buttons and folding. Every change of a value is
//! one `scene.entity.set` command at the row's path (one undo step), kept inside the field's
//! range; while a number is dragged the viewport draws the value it would take. With several
//! entities selected a change writes each of them (a number of a vector: that number of each
//! entity's own vector) as one atomic `cmd.batch`, one undo step.

use std::collections::BTreeSet;

use atlas_command::Step;
use atlas_project::EntityRow;
use atlas_reflect::Value;
use atlas_ui::input::{Button, Dispatch, EventKind, Key, Modifiers, PointerEvent, PointerKind};
use atlas_ui::widgets::WidgetEvent;
use atlas_ui::{Action, LocalKey, NodeKind, UiNode};
use atlas_ui_host::WHEEL_LINE_PX;
use atlas_ui_text::FieldEvent;

use super::expression::evaluate;
use super::inspector::{
    Inspector, Part, Refused, Scrub, Typing, ADD_MENU, ADD_SEARCH, CHOICE_MENU, COMPLETE, FILTER,
    GRID, MORE, ROW_MENU, SIMPLE, SLIDER, STEP_DOWN, STEP_UP, SWATCH,
};
use super::inspector_clip::has_menu;
use super::inspector_list::{ListOp, ITEM_ADD, ITEM_DOWN, ITEM_REMOVE, ITEM_UP};
use super::inspector_rows::{rows, Mode, Row, RowKind};
use super::number::{dragged, hex, parse_hex, show, to_linear, to_srgb};
use crate::commands::{REDO, UNDO};
use crate::panel::{PanelCx, PanelEvent};
use crate::project::{obj, text};

/// The slider thumb's width (its centre travels the track inside half of it at each end).
const THUMB: f32 = 12.0; // fixed: the slider thumb of the approved canvas
/// Pixels a press moves before it is a drag.
const SLOP: f32 = 3.0; // fixed: the usual drag threshold of desktop systems
/// The largest size of a typed number.
const RANGE: f64 = 1.0e15; // fixed: the number field range when the type gives none (exact in f64)

/// The id of the number at `index` of a row.
fn field_id(row: &str, index: Option<usize>) -> String {
    index.map_or_else(|| row.to_owned(), |i| format!("{row}#{i}"))
}

/// The row key and index of a number's field id.
fn split_id(id: &str) -> (&str, Option<usize>) {
    match id.split_once('#') {
        Some((k, i)) => (k, i.parse::<usize>().ok()),
        None => (id, None),
    }
}

impl Inspector {
    /// The row a node is in, and the child of the row that holds it.
    pub(super) fn row_of(
        &self,
        cx: &PanelCx<'_>,
        node: Option<UiNode>,
    ) -> Option<(String, UiNode)> {
        let grid = LocalKey::named(GRID);
        let mut n = node?;
        let mut child = n;
        loop {
            let parent = cx.tree.parent(n)?;
            if cx.tree.local_key(parent) == Some(grid) {
                return self
                    .names
                    .get(&cx.tree.local_key(n)?)
                    .map(|k| (k.clone(), child));
            }
            child = n;
            n = parent;
        }
    }

    /// Which part of `row` the child `child` is.
    fn part_of(cx: &PanelCx<'_>, row: &Row, child: UiNode) -> Option<(Part, Option<usize>)> {
        let key = cx.tree.local_key(child)?;
        match &row.kind {
            RowKind::Scalar(v) if !matches!(v, Value::Str(_) | Value::Bool(_)) => {
                if key == LocalKey::named(&row.key) {
                    Some((Part::Number, None))
                } else if key == LocalKey::named(SLIDER) {
                    Some((Part::Slider, None))
                } else {
                    (key == LocalKey::named("label")).then_some((Part::Handle, None))
                }
            }
            RowKind::Vector(v) => (0..v.values.len()).find_map(|i| {
                if key == LocalKey::named(&field_id(&row.key, Some(i))) {
                    Some((Part::Number, Some(i)))
                } else {
                    (key == LocalKey::named(&format!("axis{i}"))).then_some((Part::Handle, Some(i)))
                }
            }),
            RowKind::Choice { .. } => {
                (key == LocalKey::named(&row.key)).then_some((Part::Choice, None))
            }
            RowKind::Color(_) => (key == LocalKey::named(SWATCH)).then_some((Part::Swatch, None)),
            _ => None,
        }
    }

    pub(super) fn row(&self, key: &str) -> Option<Row> {
        self.rows.iter().find(|r| r.key == key).cloned()
    }

    /// Runs `steps` as one undo step (one command, or one atomic batch); a refusal marks
    /// `field` invalid with the code and its first hint.
    pub(super) fn run_steps(&mut self, cx: &mut PanelCx<'_>, field: &str, steps: &[Step]) {
        if steps.is_empty() {
            return;
        }
        match cx.shared.run_batch(steps) {
            Ok(_) => {
                self.refused.remove(field);
            }
            Err(e) => {
                let d = e.to_diagnostic();
                let tip = d
                    .hints
                    .first()
                    .cloned()
                    .unwrap_or_else(|| d.code.to_string());
                self.refused.insert(
                    field.to_owned(),
                    Refused {
                        tip: format!("{} {tip}", d.code),
                    },
                );
            }
        }
        self.rebuild = true;
    }

    /// Sets `path` on every selected entity that has the row `key`, to what `make` gives for
    /// that entity and its own row (none: that entity is left as it is); one undo step.
    pub(super) fn write_each(
        &mut self,
        cx: &mut PanelCx<'_>,
        field: &str,
        key: &str,
        path: &str,
        make: impl Fn(&EntityRow, &Row) -> Option<Value>,
    ) {
        let sets: Vec<Value> = {
            let Some(p) = cx.shared.project.as_ref() else {
                return;
            };
            let Some(scene) = p.scene() else { return };
            let types = p.components();
            let unfolded = BTreeSet::new();
            let of = |id: &String| {
                let e = scene.entity(id)?;
                let own = rows(e, types, &unfolded, Mode::Complete);
                let row = own.iter().find(|r| r.key == key)?;
                Some(row.sets(id, path, make(e, row)?))
            };
            self.selected.iter().filter_map(of).flatten().collect()
        };
        self.run_sets(cx, field, sets);
    }

    /// Runs `sets` (`{id, path, value}` each) as one undo step; a refusal marks `field` invalid.
    pub(super) fn run_sets(&mut self, cx: &mut PanelCx<'_>, field: &str, mut sets: Vec<Value>) {
        // One entity: `scene.entity.set`; several: one `scene.entity.set_many`, which writes
        // them in one pass of the text (a batch of sets would read the scene once per entity).
        let step = match sets.len() {
            0 => return,
            1 => Step::new("scene.entity.set", sets.remove(0)),
            _ => Step::new("scene.entity.set_many", obj(&[("sets", Value::List(sets))])),
        };
        self.run_steps(cx, field, &[step]);
    }

    /// Sets the row's value on every selected entity (one undo step); a refusal marks `field`
    /// invalid.
    pub(super) fn set(&mut self, cx: &mut PanelCx<'_>, field: &str, row: &Row, value: Value) {
        let Some(path) = row.path() else { return };
        self.write_each(cx, field, &row.key, &path, move |_, _| Some(value.clone()));
    }

    /// With several entities selected, a project command the inspector's own buttons and menus
    /// raise for the primary entity (add or remove a component, a dropdown's name) runs for
    /// every selected entity as one undo step. `true` when it took the command.
    pub(super) fn command_for_all(&mut self, cx: &mut PanelCx<'_>, id: &str, args: &Value) -> bool {
        let for_primary =
            matches!(args.field("id"), Some(Value::Str(s)) if Some(s) == self.entity.as_ref());
        if self.selected.len() < 2 || !for_primary {
            return false;
        }
        let steps: Vec<Step> = match (id, args.field("component")) {
            ("scene.component.add" | "scene.component.remove", Some(Value::Str(component))) => {
                let Some(scene) = cx.shared.project.as_ref().and_then(|p| p.scene()) else {
                    return false;
                };
                let adding = id == "scene.component.add";
                self.selected
                    .iter()
                    .filter(|e| {
                        let has = scene
                            .entity(e)
                            .is_some_and(|row| row.fields.iter().any(|(n, _)| n == component));
                        has != adding
                    })
                    .map(|e| {
                        let args = obj(&[("id", text(e)), ("component", text(component))]);
                        Step::new(id, args)
                    })
                    .collect()
            }
            ("scene.entity.set", _) => {
                let (Some(path), Some(value)) = (args.field("path"), args.field("value")) else {
                    return false;
                };
                let sets = self
                    .selected
                    .iter()
                    .map(|e| {
                        obj(&[
                            ("id", text(e)),
                            ("path", path.clone()),
                            ("value", value.clone()),
                        ])
                    })
                    .collect();
                vec![Step::new(
                    "scene.entity.set_many",
                    obj(&[("sets", Value::List(sets))]),
                )]
            }
            _ => return false,
        };
        self.run_steps(cx, id, &steps);
        true
    }

    /// Shows `value` at the row's path in the viewport, with nothing written.
    pub(super) fn preview_view(&self, cx: &mut PanelCx<'_>, row: &Row, value: &Value) {
        let (Some(entity), Some(path)) = (self.entity.as_deref(), row.path()) else {
            return;
        };
        let shared = &mut *cx.shared;
        if let Some(scene) = shared.project.as_ref().and_then(|p| p.scene()) {
            let (path, value) = match scene.entity(entity) {
                Some(e) => row.whole(e, value).unwrap_or((path, value.clone())),
                None => (path, value.clone()),
            };
            shared.view.preview(scene, entity, &path, &value);
        }
    }

    /// Puts the viewport back on the scene after a preview.
    pub(super) fn end_preview(cx: &mut PanelCx<'_>) {
        let shared = &mut *cx.shared;
        if let Some(scene) = shared.project.as_ref().and_then(|p| p.scene()) {
            shared.view.end_preview(scene);
        }
    }

    /// Sets the number of the field id to `v`, kept in the field's range (one command;
    /// nothing when it is unchanged).
    fn set_number(&mut self, cx: &mut PanelCx<'_>, field: &str, v: f64) {
        let (key, index) = split_id(field);
        let Some(row) = self.row(key) else { return };
        let v = row.clamp(v);
        if row.number(index) == Some(v) && !row.is_mixed(index) {
            return;
        }
        let Some(path) = row.path() else { return };
        // Each entity's own row: a vector keeps its other numbers.
        self.write_each(cx, field, &row.key, &path, |_, own| {
            own.with_number(index, v)
        });
    }

    /// Moves the slider being dragged to the pointer at `x`: the value at that point of its
    /// track (the thumb's centre follows the pointer), on the field's step grid, shown in the
    /// inspector and the viewport; the release runs one command.
    fn slide_to(&mut self, cx: &mut PanelCx<'_>, x: f32) {
        let Some((field, [left, width])) = self
            .scrub
            .as_ref()
            .and_then(|s| Some((s.field.clone(), s.track?)))
        else {
            return;
        };
        let Some(row) = self.row(&field) else { return };
        let Some([min, max]) = row.slider_range() else {
            return;
        };
        let usable = (width - THUMB).max(f32::EPSILON);
        let frac = f64::from(((x - left - THUMB / 2.0) / usable).clamp(0.0, 1.0));
        let v = atlas_ui::widgets::snap(min + frac * (max - min), min, max, row.step());
        if let Some(value) = row.with_number(None, v) {
            self.preview_view(cx, &row, &value);
        }
        self.preview = Some((field, v));
        self.rebuild = true;
    }

    /// Commits typed text.
    fn commit(&mut self, cx: &mut PanelCx<'_>, field: &str, typed: &str) {
        let (key, _) = split_id(field);
        let Some(row) = self.row(key) else { return };
        let mixed = row.is_mixed(None);
        if mixed && typed.is_empty() {
            // A mixed field left empty: nothing was typed, every entity keeps its value.
            return;
        }
        match &row.kind {
            RowKind::Name => {
                let steps: Vec<Step> = {
                    let scene = cx.shared.project.as_ref().and_then(|p| p.scene());
                    let named = |id: &str| {
                        scene
                            .and_then(|s| s.entity(id))
                            .and_then(|e| e.name.as_deref())
                            == Some(typed)
                    };
                    self.selected
                        .iter()
                        .filter(|id| !named(id))
                        .map(|id| {
                            let args = obj(&[("id", text(id)), ("name", text(typed))]);
                            Step::new("scene.entity.rename", args)
                        })
                        .collect()
                };
                self.run_steps(cx, field, &steps);
            }
            RowKind::Scalar(Value::Str(old)) => {
                if mixed || old != typed {
                    self.set(cx, field, &row, Value::Str(typed.to_owned()));
                }
            }
            RowKind::Color(old) => {
                let Some(mut typed) = parse_hex(typed) else {
                    return;
                };
                // The text is the colour as a screen has it, the file's is linear; the text it
                // had changes nothing (a byte is coarser than a channel).
                let same = parse_hex(&hex(&to_srgb(old))).as_ref() == Some(&typed);
                if typed.len() == 3 && old.len() == 4 {
                    typed.push(old[3]);
                }
                let channels = to_linear(&typed);
                if mixed || !same {
                    let value = Value::List(channels.into_iter().map(Value::Float).collect());
                    self.set(cx, field, &row, value);
                }
            }
            RowKind::Scalar(_) | RowKind::Vector(_) => self.commit_number(cx, &row, field, typed),
            _ => {}
        }
    }

    /// Writes the value of the text typed into a number and ends the edit; the text as it was
    /// shown, or none, writes nothing. A text with no value stays in its field with the reason.
    fn commit_number(&mut self, cx: &mut PanelCx<'_>, row: &Row, field: &str, typed: &str) {
        // A field that goes as its edit ends (`Escape`) still says it lost the focus.
        if !self.typing.contains_key(field) {
            return;
        }
        let (_, index) = split_id(field);
        self.rebuild = true;
        let shown = row
            .number(index)
            .filter(|_| !row.is_mixed(index))
            .map(|v| show(v, row.is_integer()));
        if typed.trim().is_empty() || shown.as_deref() == Some(typed) {
            self.typing.remove(field);
            return;
        }
        match evaluate(typed) {
            Ok(v) => {
                self.typing.remove(field);
                let least = if row.is_unsigned() { 0.0 } else { -RANGE };
                self.set_number(cx, field, v.clamp(least, RANGE));
            }
            Err(e) => {
                let t = self.typing.entry(field.to_owned()).or_default();
                typed.clone_into(&mut t.text);
                t.error = Some(e);
            }
        }
    }

    /// Opens the component menu (Reset, Copy, Paste) of the row `key` at `at`, when the row has
    /// one.
    fn open_row_menu(&mut self, cx: &mut PanelCx<'_>, key: &str, at: [f32; 2]) {
        let Some(row) = self.row(key).filter(has_menu) else {
            return;
        };
        self.menu_row = Some(row.key);
        cx.open_menu = Some((vec![ROW_MENU.to_owned()], at));
        self.rebuild = true;
    }

    fn toggle_flag(&mut self, cx: &mut PanelCx<'_>, row_key: &str, checked: bool) {
        if let Some(row) = self.row(row_key) {
            self.set(cx, row_key, &row, Value::Bool(checked));
        }
    }

    /// Turns the number at `index` of `row` into a text field: its number selected, or the
    /// character `first` that began the edit.
    fn start_typing(
        &mut self,
        cx: &mut PanelCx<'_>,
        row: &Row,
        index: Option<usize>,
        first: Option<&str>,
    ) {
        let field = field_id(&row.key, index);
        self.scrub = None;
        self.preview = None;
        self.rebuild = true;
        if let Some(t) = self.typing.get_mut(&field) {
            // A character that came before the field was shown.
            match first {
                Some(c) if t.seeded => t.text.push_str(c),
                Some(c) => {
                    c.clone_into(&mut t.text);
                    t.seeded = true;
                }
                None => {}
            }
        } else {
            let shown = row
                .number(index)
                .filter(|_| !row.is_mixed(index))
                .map_or_else(String::new, |v| show(v, row.is_integer()));
            let typing = Typing {
                text: first.map_or(shown, str::to_owned),
                seeded: first.is_some(),
                error: None,
            };
            self.typing.insert(field.clone(), typing);
        }
        cx.focus_field = Some(field);
    }

    fn pointer(
        &mut self,
        cx: &mut PanelCx<'_>,
        p: &PointerEvent,
        hit: Option<(Row, Part, Option<usize>)>,
        track: Option<[f32; 2]>,
    ) {
        match p.kind {
            PointerKind::Down if p.button == Some(Button::Left) => {
                if let (Some((row, Part::Slider, _)), Some(track)) = (&hit, track) {
                    self.scrub = Some(Scrub {
                        field: row.key.clone(),
                        origin: p.position[0],
                        start: row.number(None).unwrap_or(0.0),
                        moved: true,
                        edits: false,
                        track: Some(track),
                    });
                    self.slide_to(cx, p.position[0]);
                    return;
                }
                let Some((row, part @ (Part::Number | Part::Handle), index)) = hit else {
                    return;
                };
                let field = field_id(&row.key, index);
                if self.typing.contains_key(&field) {
                    return;
                }
                if let Some(start) = row.number(index) {
                    self.scrub = Some(Scrub {
                        field,
                        origin: p.position[0],
                        start,
                        moved: false,
                        edits: part == Part::Number,
                        track: None,
                    });
                }
            }
            PointerKind::Move => {
                if self.scrub.as_ref().is_some_and(|s| s.track.is_some()) {
                    self.slide_to(cx, p.position[0]);
                    return;
                }
                let Some(s) = self.scrub.as_mut() else { return };
                let dx = p.position[0] - s.origin;
                s.moved |= dx.abs() >= SLOP;
                if !s.moved {
                    return;
                }
                let (start, field) = (s.start, s.field.clone());
                let (key, index) = split_id(&field);
                let Some(row) = self.row(key) else { return };
                let v = row.clamp(dragged(
                    start,
                    dx,
                    row.step(),
                    row.is_integer(),
                    p.modifiers,
                ));
                if let Some(value) = row.with_number(index, v) {
                    self.preview_view(cx, &row, &value);
                }
                self.preview = Some((field, v));
                self.rebuild = true;
            }
            PointerKind::Up => {
                let Some(s) = self.scrub.take() else { return };
                if let (true, Some((field, v))) = (s.moved, self.preview.take()) {
                    Self::end_preview(cx);
                    self.set_number(cx, &field, v);
                } else if s.edits && !s.moved {
                    let (key, index) = split_id(&s.field);
                    if let Some(row) = self.row(key) {
                        self.start_typing(cx, &row, index, None);
                    }
                }
                self.rebuild = true;
            }
            PointerKind::Wheel => {
                let Some((row, Part::Number | Part::Handle, index)) = hit else {
                    return;
                };
                let lines = -p.wheel[1] / WHEEL_LINE_PX;
                let steps = if lines.abs() < 1.0 {
                    lines.signum()
                } else {
                    lines.round()
                };
                let field = field_id(&row.key, index);
                if self.typing.contains_key(&field) {
                    return;
                }
                if let Some(start) = row.number(index) {
                    let v = row.stepped(start, f64::from(steps), p.modifiers);
                    self.set_number(cx, &field, v);
                }
            }
            PointerKind::Cancel => {
                self.scrub = None;
                if self.preview.take().is_some() {
                    Self::end_preview(cx);
                }
                self.rebuild = true;
            }
            PointerKind::Down => {}
        }
    }

    fn action(&mut self, cx: &mut PanelCx<'_>, d: &Dispatch) {
        if self.picker_event(cx, d) {
            return;
        }
        let node = cx.tree.find(d.target);
        let found = self.row_of(cx, node);
        let hit = found.as_ref().and_then(|(key, child)| {
            let row = self.row(key)?;
            let (part, index) = Self::part_of(cx, &row, *child)?;
            Some((row, part, index))
        });
        match &d.event {
            EventKind::Pointer(p)
                if p.kind == PointerKind::Down && p.button == Some(Button::Right) =>
            {
                if let Some((key, _)) = &found {
                    self.open_row_menu(cx, key, p.position);
                }
            }
            EventKind::Pointer(p) => {
                let track = found
                    .as_ref()
                    .filter(|_| matches!(&hit, Some((_, Part::Slider, _))))
                    .and_then(|(_, child)| cx.tree.layout_abs_rect(*child))
                    .map(|r| [r.x, r.w]);
                self.pointer(cx, p, hit, track);
            }
            // A digit, a sign, a decimal mark or a `(` on a focused number begins its edit.
            EventKind::Text(t) => {
                if let Some((row, Part::Number, index)) = hit {
                    let begins = t.starts_with(|c: char| {
                        c.is_ascii_digit() || matches!(c, '-' | '+' | '.' | ',' | '(')
                    });
                    let field = field_id(&row.key, index);
                    let shown = node.and_then(|n| cx.tree.kind(n)) == Some(NodeKind::TextInput);
                    if !shown && (begins || self.typing.contains_key(&field)) {
                        self.start_typing(cx, &row, index, Some(t));
                    }
                }
            }
            EventKind::Key(k) if k.pressed && k.key == Key::Enter && Self::in_search(cx, node) => {
                self.add_only(cx);
            }
            EventKind::Key(k) if k.pressed => {
                let Some((row, part @ (Part::Number | Part::Slider), index)) = hit else {
                    return;
                };
                let field = field_id(&row.key, index);
                if node.and_then(|n| cx.tree.kind(n)) == Some(NodeKind::TextInput) {
                    self.typing_key(cx, &row, index, k.key, k.modifiers);
                    return;
                }
                let slider = part == Part::Slider;
                let steps = match k.key {
                    Key::Up => 1.0,
                    Key::Down => -1.0,
                    Key::Right if slider => 1.0,
                    Key::Left if slider => -1.0,
                    // The box keeps the editing chords from the shell; it has no text to undo.
                    Key::Char(c) if k.modifiers.contains(Modifiers::CTRL) => {
                        let back = !k.modifiers.contains(Modifiers::SHIFT);
                        let id = match (c.to_ascii_lowercase(), back) {
                            ('z', true) => UNDO,
                            ('z', false) | ('y', _) => REDO,
                            _ => return,
                        };
                        let _ = cx.shared.run(id, obj(&[]));
                        return;
                    }
                    Key::Enter => {
                        self.start_typing(cx, &row, index, None);
                        return;
                    }
                    _ => return,
                };
                if let Some(start) = row.number(index) {
                    let v = row.stepped(start, steps, k.modifiers);
                    self.set_number(cx, &field, v);
                }
            }
            EventKind::Click {
                button: Button::Left,
            } => self.click(cx, node, found.map(|(k, _)| k), hit),
            _ => {}
        }
    }

    /// A key on a number being typed into: the field system edits the text; the up and down
    /// arrows take its value, one step on, and end the edit. A key that ended the edit leaves the
    /// focus on the number.
    fn typing_key(
        &mut self,
        cx: &mut PanelCx<'_>,
        row: &Row,
        index: Option<usize>,
        key: Key,
        modifiers: Modifiers,
    ) {
        let field = field_id(&row.key, index);
        let steps = match key {
            Key::Up => 1.0,
            Key::Down => -1.0,
            Key::Enter | Key::Escape if !self.typing.contains_key(&field) => {
                cx.focus_field = Some(field);
                return;
            }
            _ => return,
        };
        let value = self.typing.get(&field).map(|t| evaluate(&t.text));
        if let Some(Ok(v)) = value {
            self.typing.remove(&field);
            self.set_number(cx, &field, row.stepped(v, steps, modifiers));
            self.rebuild = true;
            cx.focus_field = Some(field);
        }
    }

    fn click(
        &mut self,
        cx: &mut PanelCx<'_>,
        node: Option<UiNode>,
        row: Option<String>,
        hit: Option<(Row, Part, Option<usize>)>,
    ) {
        if let Some((colour, Part::Swatch, _)) = &hit {
            self.toggle_picker(cx, colour, node);
            return;
        }
        if self.picking.take().is_some() {
            self.rebuild = true;
        }
        let local = node.and_then(|n| cx.tree.local_key(n));
        for (name, mode) in [(SIMPLE, Mode::Simple), (COMPLETE, Mode::Complete)] {
            if local == Some(LocalKey::named(name)) {
                self.mode = mode;
                self.rebuild = true;
                return;
            }
        }
        let Some(row) = row else { return };
        for (name, steps) in [(STEP_DOWN, -1.0), (STEP_UP, 1.0)] {
            if local != Some(LocalKey::named(name)) {
                continue;
            }
            let found = self.row(&row);
            if let Some(start) = found.as_ref().and_then(|r| r.number(None)) {
                let v = found.map_or(start, |r| r.stepped(start, steps, Modifiers::NONE));
                self.set_number(cx, &row, v);
            }
            return;
        }
        let below = |cx: &PanelCx<'_>| {
            node.and_then(|n| cx.tree.layout_abs_rect(n))
                .map_or([0.0, 0.0], |r| [r.x, r.y + r.h])
        };
        if let Some((choice, Part::Choice, _)) = hit {
            self.choosing = Some(choice.key);
            cx.open_menu = Some((vec![CHOICE_MENU.to_owned()], below(cx)));
            self.rebuild = true;
            return;
        }
        if local == Some(LocalKey::named(MORE)) {
            let at = below(cx);
            self.open_row_menu(cx, &row, at);
            return;
        }
        let button = [ITEM_ADD, ITEM_UP, ITEM_DOWN, ITEM_REMOVE]
            .into_iter()
            .find(|b| local == Some(LocalKey::named(b)));
        let found = self.row(&row);
        if let (Some(b), Some(r)) = (button, &found) {
            if let Some(op) = ListOp::of_button(b, r.item) {
                self.run_list_op(cx, r, op);
            }
            return;
        }
        if local == Some(LocalKey::named("add")) {
            self.add_query.clear();
            cx.open_menu = Some((vec![ADD_MENU.to_owned()], below(cx)));
            cx.focus_field = Some(ADD_SEARCH.to_owned());
            self.rebuild = true;
        } else if let Some(RowKind::List { .. }) = found.as_ref().map(|r| &r.kind) {
            if !self.folded.remove(&row) {
                self.folded.insert(row);
            }
            self.rebuild = true;
        } else if let Some(name) = row.strip_prefix("c:") {
            if local != Some(LocalKey::named("remove")) && !self.folded.remove(name) {
                self.folded.insert(name.to_owned());
            }
            self.rebuild = true;
        }
    }

    /// Reacts to one event of the panel.
    pub(super) fn event(&mut self, cx: &mut PanelCx<'_>, event: &PanelEvent<'_>) {
        match event {
            PanelEvent::Field {
                id,
                event: FieldEvent::Committed { text, .. },
            } => {
                self.commit(cx, id, text);
            }
            PanelEvent::Field {
                id,
                event: FieldEvent::Reverted { .. },
            } => {
                if self.typing.remove(*id).is_some() {
                    self.rebuild = true;
                }
            }
            PanelEvent::Field {
                id,
                event: FieldEvent::Changed { text, .. },
            } => {
                if *id == ADD_SEARCH {
                    self.add_query.clone_from(text);
                    self.rebuild = true;
                }
                if *id == FILTER {
                    self.filter.clone_from(text);
                    self.rebuild = true;
                }
                if let Some(t) = self.typing.get_mut(*id) {
                    t.text.clone_from(text);
                    self.rebuild |= t.error.take().is_some();
                }
                self.refused.remove(*id);
            }
            PanelEvent::Widget(WidgetEvent::Toggled { node, checked }) => {
                let at = cx.tree.find(*node);
                if let Some((row, _)) = self.row_of(cx, at) {
                    self.toggle_flag(cx, &row, *checked);
                }
            }
            PanelEvent::Action(Action::Event(d)) => self.action(cx, d),
            _ => {}
        }
    }
}
