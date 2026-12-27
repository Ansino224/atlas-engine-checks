//! The inspector's menus: the add-component menu (a search field over a scrolling list of the
//! component types the selection lacks, then the project's behaviour scripts with their language,
//! filtered by the shown or the reflected name) and the
//! menu of a dropdown's names. Each item runs its project command; with several entities
//! selected the inspector takes the command over and runs it for each of them as one step.

use std::collections::BTreeSet;

use atlas_ui::widgets::{menu, MenuEntry, MenuItemSpec, Metrics, Widget};
use atlas_ui::UiNode;

use super::inspector::{Inspector, ADD_BOX, ADD_MENU, ADD_SEARCH, CHOICE_MENU};
use super::inspector_rows::RowKind;
use super::inspector_script::tag;
use super::pick_list::{pick_list, PickList};
use crate::commands::MENUS_CLOSE;
use crate::panel::{path_from, FieldDecl, PanelCx, Shared};
use crate::project::{obj, text, Project};
use crate::shared::title_case;

/// The width of the add menu.
const ADD_W: f32 = 240.0; // fixed: a component name and some air, like the other menus

/// The name of the title over the scripts; no component can have it.
const ADD_SCRIPTS: &str = "scripts:"; // fixed: a node name

impl Inspector {
    /// The component types the add menu offers for `query`: registered, not enum types, not on
    /// every selected entity, whose shown or reflected name contains the query (any case).
    fn add_choices(&self, shared: &Shared, query: &str) -> Vec<(String, String)> {
        let Some(p) = &*shared.project else {
            return Vec::new();
        };
        let present: BTreeSet<&str> = self
            .rows
            .iter()
            .filter_map(|r| match r.kind {
                RowKind::Section { .. } => r.component.as_deref(),
                _ => None,
            })
            .collect();
        let query = query.to_lowercase();
        let types = p.components();
        let named = types.names().map(|n| (n, shared.component_name(n)));
        let scripts = types.script_names().map(|n| (n, title_case(n)));
        named
            .filter(|(n, _)| types.info(n).is_some_and(|i| i.variants.is_empty()))
            .chain(scripts)
            .filter(|(n, _)| !present.contains(n))
            .map(|(n, shown)| (n.to_owned(), shown))
            .filter(|(n, shown)| {
                query.is_empty()
                    || shown.to_lowercase().contains(&query)
                    || n.to_lowercase().contains(&query)
            })
            .collect()
    }

    /// The add menu: the search field, then the list of choices in a scroll.
    pub(super) fn add_menu(
        &self,
        shared: &Shared,
        m: &Metrics,
        fields: &mut Vec<FieldDecl>,
    ) -> Widget {
        let types = shared.project.as_ref().map(Project::components);
        let script = |name: &str| types.and_then(|types| types.script(name));
        let choices = self.add_choices(shared, "");
        let scripts = choices.iter().any(|(name, _)| script(name).is_some());
        let all = choices.len() + usize::from(scripts);
        let mut items: Vec<MenuItemSpec> = self
            .entity
            .iter()
            .flat_map(|id| {
                let of = |(name, shown): (String, String)| {
                    let mut item = MenuItemSpec::new(&name, &shown);
                    item.command = Some((
                        "scene.component.add".to_owned(),
                        obj(&[("id", text(id)), ("component", text(&name))]),
                    ));
                    item.shortcut = script(&name).map(|s| tag(s).to_owned());
                    item
                };
                self.add_choices(shared, &self.add_query)
                    .into_iter()
                    .map(of)
            })
            .collect();
        // The scripts are last, under a title nobody can choose.
        if let Some(at) = items.iter().position(|item| script(&item.id).is_some()) {
            let title = shared.text("inspector.script.section", &[]);
            let mut head = MenuItemSpec::new(ADD_SCRIPTS, &title);
            head.enabled = false;
            items.insert(at, head);
        }
        let of = PickList {
            name: ADD_MENU,
            search: ADD_SEARCH,
            query: &self.add_query,
            all,
            width: ADD_W,
        };
        pick_list(of, &items, shared, m, fields)
    }

    /// Whether `node` is the search field of the add menu.
    pub(super) fn in_search(cx: &PanelCx<'_>, node: Option<UiNode>) -> bool {
        let content = cx.node.and_then(|n| {
            let path = [ADD_MENU, ADD_BOX, ADD_SEARCH].map(str::to_owned);
            path_from(cx.tree, n, &path)
        });
        content.is_some() && content == node
    }

    /// `Enter` in the search field: the only component it leaves is added, as a click on it
    /// does, and the menu closes; with several or none nothing happens.
    pub(super) fn add_only(&mut self, cx: &mut PanelCx<'_>) {
        let choices = self.add_choices(cx.shared, &self.add_query);
        let ([(name, _)], Some(id)) = (choices.as_slice(), &self.entity) else {
            return;
        };
        let args = obj(&[("id", text(id)), ("component", text(name))]);
        let command = "scene.component.add";
        // A refusal is reported by the command itself.
        if !self.command_for_all(cx, command, &args) {
            let _ = cx.shared.run(command, args);
        }
        let _ = cx.shared.run(MENUS_CLOSE, obj(&[]));
    }

    /// The menu of the names of the dropdown being chosen.
    pub(super) fn choice_menu(&self, shared: &Shared, m: &Metrics) -> Widget {
        let mut entries = Vec::new();
        let row = self
            .choosing
            .as_ref()
            .and_then(|k| self.rows.iter().find(|r| r.key == *k));
        if let (Some(id), Some(row)) = (&self.entity, row) {
            if let (RowKind::Choice { options, current }, Some(path)) = (&row.kind, row.path()) {
                for option in options {
                    let shown = shared.choice_name(option);
                    let mut item = MenuItemSpec::new(option, &shown);
                    item.checked = Some(option == current && !row.is_mixed(None));
                    item.command = Some((
                        "scene.entity.set".to_owned(),
                        obj(&[
                            ("id", text(id)),
                            ("path", text(&path)),
                            ("value", text(option)),
                        ]),
                    ));
                    entries.push(MenuEntry::Item(item));
                }
            }
        }
        menu(CHOICE_MENU, m, &entries)
    }
}
