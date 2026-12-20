//! The fields that name a file of the project ([`atlas_project::SCENE_FILE_FIELDS`]) or an entity
//! of the scene: a button with the file or the entity's name, or None, that opens a picker of the
//! files of its kind or of the entities, with a search; a file of that kind dragged from the Files panel onto the row sets it ([`DROP`]).

use atlas_command::CommandSpec;
use atlas_project::SCENE_FILE_FIELDS;
use atlas_reflect::Value;
use atlas_ui::input::{Button, EventKind};
use atlas_ui::widgets::{MenuItemSpec, Metrics, Widget};
use atlas_ui::{Action, LocalKey};
use atlas_ui_style::Theme;
use atlas_ui_text::FieldEvent;

use super::files::list::extension;
use super::files::{is_model, Listing};
use super::inspector::{Inspector, GRID};
use super::inspector_parts::drop_button;
use super::inspector_rows::{nameable, Row, RowKind};
use super::pick_list::{found, pick_list, PickList};
use crate::commands::spec;
use crate::panel::{FieldDecl, PanelCx, PanelEvent, Shared};
use crate::project::{obj, text};

/// Sets the field under the point `at` (window pixels) to the file `path`, when it takes it.
pub const DROP: &str = "inspector.drop"; // fixed: a command id
/// The name of the picker.
pub const MENU: &str = "assets";
/// The name of the picker's search field.
pub const SEARCH: &str = "asset-search";
/// The item that clears the field.
const NONE: &str = "none";
/// The width of the picker.
const WIDTH: f32 = 280.0; // fixed: a path of three folders
/// The most files or entities listed; the search narrows them.
const MOST: usize = 200; // fixed: a bound on the nodes of a menu

/// Whether the field `field` of `component` takes the file at `path`.
fn takes(component: &str, field: &str, path: &str, listing: &Listing) -> bool {
    let is = |kinds: &[&str]| kinds.contains(&extension(path));
    let document = |kind: &str| listing.document_type(path) == Some(kind);
    match (component, field) {
        ("Mesh", "path") | ("Animator", "skeleton") => is_model(path),
        ("Mesh", "material") => document("material"),
        ("Mesh", "texture") => is(&["png", "jpg", "jpeg"]),
        ("AudioSource", "sound") => is(&["wav", "ogg", "qoa"]) || document("sound_asset"),
        ("Animator", "graph") => document("anim_graph"),
        ("Collider", "material") => document("physics_material"),
        ("UiScreen", "document") => document("ui"),
        _ => false,
    }
}

/// The component and field of a row that names a file.
pub(super) fn asset_of(row: &Row) -> Option<(&str, &str)> {
    let (c, f) = (row.component.as_deref()?, row.field.as_deref()?);
    let named = SCENE_FILE_FIELDS.contains(&(c, f)) && row.item.is_none();
    (named && matches!(row.kind, RowKind::Scalar(Value::Str(_)))).then_some((c, f))
}

/// Whether a row names an entity of the scene.
pub(super) fn is_reference(row: &Row) -> bool {
    let (Some(c), Some(f)) = (row.component.as_deref(), row.field.as_deref()) else {
        return false;
    };
    matches!(row.kind, RowKind::Scalar(Value::Str(_)))
        && atlas_scene::field_meaning(c, f) == Some(atlas_scene::FieldMeaning::Entity)
}

/// Whether a row opens the picker.
pub(super) fn has_picker(row: &Row) -> bool {
    asset_of(row).is_some() || is_reference(row)
}

/// The command of this file.
pub(super) fn spec_of() -> CommandSpec {
    spec(DROP, "Set the field under a point to a file (path, at)")
        .title("cmd.inspector.drop")
        .category("edit")
        .when(crate::commands::PROJECT_OPEN)
}

/// The state of the picker.
#[derive(Debug, Default)]
pub struct Picker {
    row: String,
    query: String,
}

impl Inspector {
    /// The button of a field that names a file or an entity (its name).
    pub(super) fn asset_button(row: &Row, value: &str, shared: &Shared, theme: &Theme) -> Widget {
        let scene = shared.project.as_ref().and_then(|p| p.scene());
        let named = scene.filter(|_| is_reference(row)).and_then(|s| {
            let e = s.entity(value)?;
            e.name.as_deref()
        });
        let shown = if row.is_mixed(None) {
            shared.text("inspector.mixed", &[])
        } else if value.is_empty() {
            shared.text("inspector.none", &[])
        } else {
            named.unwrap_or(value).to_owned()
        };
        drop_button(&row.key, &shown, theme)
    }

    /// The command that sets a row's field to `value`, for the primary entity (every selected one
    /// takes it: the inspector runs it for each).
    fn set_text(&self, row: &Row, value: &str) -> Option<(String, Value)> {
        let set = obj(&[
            ("id", text(self.entity.as_ref()?)),
            ("path", text(&row.path()?)),
            ("value", text(value)),
        ]);
        Some(("scene.entity.set".to_owned(), set))
    }

    /// The picker of the row it was opened for: None, then the files the field takes.
    pub(super) fn asset_menu(
        &self,
        shared: &Shared,
        m: &Metrics,
        fields: &mut Vec<FieldDecl>,
    ) -> Widget {
        let open = self.assets.as_ref();
        let query = open.map_or("", |p| p.query.as_str());
        let row = open.and_then(|p| self.rows.iter().find(|r| r.key == p.row));
        let listing = shared.live.as_ref().map(crate::live::LiveFiles::listing);
        let (mut all, mut items) = (0, Vec::new());
        if let Some(row) = row {
            // The id of the item, what it shows and the value it sets.
            let mut item = |id: &str, title: &str, value: &str, words: &[&str]| {
                all += 1;
                if id == NONE || found(query, words) {
                    let mut spec = MenuItemSpec::new(id, title);
                    spec.command = self.set_text(row, value);
                    items.push(spec);
                }
            };
            item(NONE, &shared.text("inspector.none", &[]), "", &[]);
            if let (Some((c, f)), Some(listing)) = (asset_of(row), listing) {
                let takes = |path: &&String| takes(c, f, path, listing);
                for path in listing.paths().iter().filter(takes).take(MOST) {
                    item(path, path, path, &[path]);
                }
            }
            let scene = shared.project.as_ref().and_then(|p| p.scene());
            if let (true, Some(scene)) = (is_reference(row), scene) {
                let within = nameable(row, &self.selected, scene);
                let others = scene.entities().iter().filter(|e| {
                    let may = within.as_ref().is_none_or(|w| w.contains(e.id.as_str()));
                    may && !self.selected.contains(&e.id)
                });
                for e in others.take(MOST) {
                    let name = e.name.as_deref().unwrap_or(&e.id);
                    item(&e.id, name, &e.id, &[name, &e.id]);
                }
            }
        }
        let of = PickList {
            name: MENU,
            search: SEARCH,
            query,
            all,
            width: WIDTH,
        };
        pick_list(of, &items, shared, m, fields)
    }

    /// An event of the picker or of a field that names a file: `true` when it took it.
    pub(super) fn asset_event(&mut self, cx: &mut PanelCx<'_>, event: &PanelEvent<'_>) -> bool {
        match event {
            PanelEvent::Field {
                id: SEARCH,
                event: FieldEvent::Changed { text, .. },
            } => {
                if let Some(p) = &mut self.assets {
                    p.query.clone_from(text);
                    self.rebuild = true;
                }
                true
            }
            PanelEvent::Field { id: SEARCH, .. } => true,
            PanelEvent::Action(Action::Event(d)) => {
                let EventKind::Click {
                    button: Button::Left,
                } = &d.event
                else {
                    return false;
                };
                let Some(node) = cx.tree.find(d.target) else {
                    return false;
                };
                let Some((key, part)) = self.row_of(cx, Some(node)) else {
                    return false;
                };
                let on_button = cx.tree.local_key(part) == Some(LocalKey::named(&key));
                let asset = self.row(&key).is_some_and(|r| has_picker(&r));
                if !on_button || !asset {
                    return false;
                }
                let at = cx
                    .tree
                    .layout_abs_rect(part)
                    .map_or([0.0, 0.0], |r| [r.x, r.y + r.h]);
                self.assets = Some(Picker {
                    row: key,
                    query: String::new(),
                });
                cx.open_menu = Some((vec![MENU.to_owned()], at));
                cx.focus_field = Some(SEARCH.to_owned());
                self.rebuild = true;
                true
            }
            _ => false,
        }
    }

    /// A file dropped on the panel: the row under it takes it when it names files of its kind.
    pub(super) fn drop_asset(&mut self, cx: &mut PanelCx<'_>, args: &Value) {
        let Some((path, at)) = crate::viewport::place::dropped(args) else {
            return;
        };
        let grid = cx
            .node
            .and_then(|n| crate::panel::path_from(cx.tree, n, &[GRID.to_owned()]));
        let under = grid.and_then(|grid| {
            cx.tree.children(grid).find(|n| {
                cx.tree.scrolled_rect(*n).is_some_and(|r| {
                    let (y, h) = (f64::from(r.y), f64::from(r.h));
                    at[1] >= y && at[1] < y + h
                })
            })
        });
        let key = under
            .and_then(|n| cx.tree.local_key(n))
            .and_then(|k| self.names.get(&k).cloned());
        let Some(row) = key.and_then(|k| self.row(&k)) else {
            return;
        };
        let taken = asset_of(&row).is_some_and(|(c, f)| {
            let listing = cx.shared.live.as_ref().map(crate::live::LiveFiles::listing);
            listing.is_some_and(|l| takes(c, f, &path, l))
        });
        if let (true, Some((id, set))) = (taken, self.set_text(&row, &path)) {
            if !self.command_for_all(cx, &id, &set) {
                let _ = cx.shared.run(&id, set);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_field_of_the_project_that_names_a_file_takes_some_kind() {
        let dir = std::env::temp_dir().join(format!("atlas-asset-kinds-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (name, head) in [
            ("a.atl", "anim_graph"),
            ("b.atl", "ui"),
            ("c.atl", "scene"),
            ("d.atl", "physics_material"),
            ("e.atl", "material"),
        ] {
            std::fs::write(dir.join(name), format!("//! atlas {head} 1\n{{}}\n")).unwrap();
        }
        let open = atlas_assets::Project::open(&dir).unwrap();
        let mut listing = Listing::default();
        assert!(listing
            .take(1, crate::panels::files::list::walk(&open))
            .is_none());
        let files = [
            "m.glb", "p.png", "p.jpeg", "s.wav", "s.ogg", "a.atl", "b.atl", "c.atl", "d.atl",
            "e.atl",
        ];
        let taken: Vec<(&str, &str, Vec<&str>)> = SCENE_FILE_FIELDS
            .iter()
            .map(|(c, f)| {
                let of = files.into_iter().filter(|p| takes(c, f, p, &listing));
                (*c, *f, of.collect())
            })
            .collect();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(
            taken,
            [
                ("Animator", "skeleton", vec!["m.glb"]),
                ("Animator", "graph", vec!["a.atl"]),
                ("AudioSource", "sound", vec!["s.wav", "s.ogg"]),
                ("Collider", "material", vec!["d.atl"]),
                ("Mesh", "path", vec!["m.glb"]),
                ("Mesh", "texture", vec!["p.png", "p.jpeg"]),
                ("Mesh", "material", vec!["e.atl"]),
                ("UiScreen", "document", vec!["b.atl"]),
            ]
        );
    }
}
