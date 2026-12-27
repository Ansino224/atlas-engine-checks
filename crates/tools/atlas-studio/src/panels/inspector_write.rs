//! What the inspector writes: each change of a value is one undo step over every selected entity
//! that has the row, one `scene.entity.set` or `scene.entity.set_many`, and a refusal marks the
//! field with its code.

use std::collections::BTreeSet;

use atlas_command::Step;
use atlas_project::EntityRow;
use atlas_reflect::Value;

use super::inspector::{Inspector, Refused};
use super::inspector_rows::{rows, Mode, Row};
use super::inspector_script::earlier;
use crate::panel::PanelCx;
use crate::project::{obj, text};

impl Inspector {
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
        let earlier = earlier(cx.shared, &sets);
        // One entity: `scene.entity.set`; several: one `scene.entity.set_many`, which writes
        // them in one pass of the text (a batch of sets would read the scene once per entity).
        let step = match sets.len() {
            0 => return,
            1 => Step::new("scene.entity.set", sets.remove(0)),
            _ => Step::new("scene.entity.set_many", obj(&[("sets", Value::List(sets))])),
        };
        let steps: Vec<Step> = std::iter::once(step).chain(earlier).collect();
        self.run_steps(cx, field, &steps);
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
}
