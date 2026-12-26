//! Lists of the game interface, the document and simulation sides (GUI1-3, ui-and-hud sections
//! 3 and 9). A `list` element binds a list field of a resource or a component (`Vec<T>`); its
//! `template` is drawn once per item, keyed by the item field `row_key` or by the index. At
//! load the list field, the key field and every binding of the template (a `field` of the row)
//! are checked against the reflected item type (`ATL-UIR-0002` otherwise); once per tick the
//! model reads every row into the state, and stamps the rows whose key or values changed, so a
//! view declares again only those rows. The view side (the window of shown rows, scrolling)
//! is `list_view.rs`.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use atlas_core::{Resources, Result};
use atlas_ecs::World;
use atlas_reflect::{Reflect, TypeInfo, Value};

use crate::binding::{field_type, path, unresolved, walk, Resolved, UiSources};
use crate::document::{Element, ElementKind, Reader};
use crate::model::{show, store, unchanged, write_text, BoundValue, LiveMut, Scratch};

impl Reader<'_> {
    /// Reads `template`, `row_key` or `row_height` of the list `e`.
    pub(crate) fn list_field(
        &self,
        e: &mut Element,
        name: &str,
        value: &Value,
        at: &str,
        depth: usize,
    ) -> Result<()> {
        match name {
            "template" => e.template = Some(Box::new(self.element(value, at, depth + 1, true)?)),
            "row_key" => {
                let key = self.text(value, at)?;
                if key.is_empty() || key.split('.').any(str::is_empty) {
                    return Err(self.fail(at, "a key field is names joined by dots"));
                }
                e.row_key = Some(key.to_owned());
            }
            _ => {
                let height = self.length(value, at)?;
                if height <= 0.0 {
                    return Err(self.fail(at, "a row height is more than zero"));
                }
                e.row_height = Some(height);
            }
        }
        Ok(())
    }

    /// Refuses a list without its binding or its template.
    pub(crate) fn check_list(&self, e: &Element, at: &str) -> Result<()> {
        if e.bind.is_none() {
            return Err(self.fail(
                &crate::document::join(at, "bind"),
                "a list binds a list field",
            ));
        }
        if e.template.is_none() {
            return Err(self.fail(
                at,
                "a list has a `template`, the element each row is drawn from",
            ));
        }
        Ok(())
    }
}

/// A bound element of a list template.
#[derive(Debug)]
struct Cell {
    kind: ElementKind,
    /// The label's format split at each `{}`.
    format: Option<Vec<String>>,
    resolved: Resolved,
}

/// One list of a screen, resolved at load.
#[derive(Debug)]
pub(crate) struct ListBinding {
    /// The index of its screen.
    pub(crate) screen: usize,
    /// The place of its rows in the screen.
    at: usize,
    resolved: Resolved,
    /// The key field of an item, `None` for the index.
    key: Option<Vec<String>>,
    cells: Vec<Cell>,
}

/// The rows of one list as last read: keys, values row by row, and the version at which each
/// row last changed.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ListLive {
    keys: Vec<String>,
    values: Vec<Option<BoundValue>>,
    stamps: Vec<u64>,
}

/// Where the lists of a screen are, and the cells of each list's template.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct ListIndex {
    /// The joined key path of a list to its index.
    by_path: BTreeMap<String, usize>,
    /// Per list, the key path of a bound template element inside the row (`""` for the
    /// template itself) to its cell.
    cells: Vec<BTreeMap<String, usize>>,
}

/// The rows of one list in a [`crate::UiState`].
#[derive(Clone, Copy, Debug)]
pub struct ListRows<'a> {
    live: &'a ListLive,
    cells: &'a BTreeMap<String, usize>,
}

impl<'a> ListRows<'a> {
    /// How many rows the list has.
    #[must_use]
    pub fn len(&self) -> usize {
        self.live.keys.len()
    }

    /// True for a list with no row.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.live.keys.is_empty()
    }

    /// The key of the row `index`: its item's key field as text, or the index.
    #[must_use]
    pub fn key(&self, index: usize) -> Option<&'a str> {
        self.live.keys.get(index).map(String::as_str)
    }

    /// Where the row `key` is now; `last` is where it was.
    pub(crate) fn find(&self, key: &str, last: usize) -> Option<usize> {
        if self.key(last) == Some(key) {
            return Some(last);
        }
        self.live.keys.iter().position(|k| k == key)
    }

    /// What the template element at the key path `path` (inside the row; `[]` for the template
    /// itself) shows in the row `index`.
    #[must_use]
    pub fn value(&self, index: usize, path: &[&str]) -> Option<&'a BoundValue> {
        self.value_at(index, &path.join("/"))
    }

    /// As [`ListRows::value`], with the joined key path.
    pub(crate) fn value_at(&self, index: usize, path: &str) -> Option<&'a BoundValue> {
        let cell = *self.cells.get(path)?;
        let at = index.checked_mul(self.cells.len())?.checked_add(cell)?;
        self.live.values.get(at)?.as_ref()
    }

    /// The version at which the row `index` last changed.
    pub(crate) fn stamp(&self, index: usize) -> u64 {
        self.live.stamps.get(index).copied().unwrap_or(0)
    }
}

impl ListIndex {
    /// How many lists the screen has.
    pub(crate) fn len(&self) -> usize {
        self.cells.len()
    }

    /// The rows of the list at the joined key path `path`.
    pub(crate) fn rows<'a>(&'a self, lists: &'a [ListLive], path: &str) -> Option<ListRows<'a>> {
        let l = *self.by_path.get(path)?;
        Some(ListRows {
            live: lists.get(l)?,
            cells: self.cells.get(l)?,
        })
    }
}

/// The bound elements of a template, with their paths inside the row.
fn cells_of<'e>(list: &'e [Element], prefix: &str, out: &mut Vec<(String, &'e Element)>) {
    for e in list {
        let path = if prefix.is_empty() {
            e.key.clone()
        } else {
            format!("{prefix}/{}", e.key)
        };
        if e.bind.is_some() {
            out.push((path.clone(), e));
        }
        cells_of(&e.children, &path, out);
    }
}

/// Resolves the lists of the screen at `screen` (document `doc` of the file `file`) into
/// `out` and `index`.
///
/// # Errors
/// `ATL-UIR-0002` for a list field that does not resolve or is not a list, or a key field or
/// row binding the item type does not have.
#[expect(
    clippy::too_many_arguments,
    reason = "the screen, its elements, the sources and the two outputs"
)]
pub(crate) fn load(
    screen: usize,
    file: &str,
    elements: &[Element],
    prefix: &str,
    sources: &UiSources,
    world: &World,
    out: &mut Vec<ListBinding>,
    index: &mut ListIndex,
) -> Result<()> {
    for e in elements {
        let key_path = if prefix.is_empty() {
            e.key.clone()
        } else {
            format!("{prefix}/{}", e.key)
        };
        if let (ElementKind::List, Some(spec), Some(template)) =
            (e.kind, &e.bind, e.template.as_deref())
        {
            let (resolved, item) = Resolved::list(spec, file, sources, world)?;
            let key = match &e.row_key {
                None => None,
                Some(field) => Some(row_field(sources, item, field).map_err(|reason| {
                    unresolved(spec, file, format!("the row key `{field}`: {reason}"))
                })?),
            };
            let mut found = Vec::new();
            if template.bind.is_some() {
                found.push((String::new(), template));
            }
            cells_of(&template.children, "", &mut found);
            let mut cells = Vec::with_capacity(found.len());
            let mut paths = BTreeMap::new();
            for (path, element) in found {
                let Some(spec) = &element.bind else { continue };
                paths.insert(path, cells.len());
                cells.push(Cell {
                    kind: element.kind,
                    format: element
                        .format
                        .as_deref()
                        .map(|f| f.split("{}").map(str::to_owned).collect()),
                    resolved: Resolved::in_row(spec, file, sources, item)?,
                });
            }
            let at = index.len();
            index.by_path.insert(key_path.clone(), at);
            index.cells.push(paths);
            out.push(ListBinding {
                screen,
                at,
                resolved,
                key,
                cells,
            });
        }
        load(
            screen,
            file,
            &e.children,
            &key_path,
            sources,
            world,
            out,
            index,
        )?;
    }
    Ok(())
}

/// Checks the field path `field` of the item type `item`.
fn row_field(
    sources: &UiSources,
    item: Option<&TypeInfo>,
    field: &str,
) -> std::result::Result<Vec<String>, String> {
    let info = item.ok_or("the items of the list are not of a registered type")?;
    let segments = path(field);
    field_type(sources.types(), info, &segments)?;
    Ok(segments)
}

impl ListBinding {
    /// Reads the rows of the list into `live`, stamping the rows that changed with
    /// `next`. Returns whether anything changed, and adds the label texts stored to `texts`.
    #[expect(
        clippy::too_many_arguments,
        reason = "the sync's sources and its kept buffers"
    )]
    pub(crate) fn sync(
        &self,
        sources: &UiSources,
        world: &World,
        resources: &Resources,
        live: &mut LiveMut<'_>,
        next: u64,
        scratch: &mut Scratch,
        texts: &mut u64,
    ) -> bool {
        let items = self
            .resolved
            .root(sources, world, resources)
            .and_then(|root| self.resolved.read_in(root))
            .map(|(items, _)| items);
        let n = self.cells.len();
        let mut changed = false;
        let mut i = 0;
        while let Some(row) = items.and_then(|items| items.index(i)) {
            changed |= self.sync_row(i, row, live, next, scratch, texts);
            i += 1;
        }
        if self.rows(live).is_some_and(|list| list.keys.len() > i) {
            if let Some(list) = self.rows_mut(live) {
                list.keys.truncate(i);
                list.values.truncate(i * n);
                list.stamps.truncate(i);
            }
            changed = true;
        }
        changed
    }

    fn rows<'a>(&self, live: &'a LiveMut<'_>) -> Option<&'a ListLive> {
        live.get()?.lists.get(self.at)
    }

    fn rows_mut<'a>(&self, live: &'a mut LiveMut<'_>) -> Option<&'a mut ListLive> {
        live.change()?.lists.get_mut(self.at)
    }

    fn sync_row(
        &self,
        i: usize,
        row: &dyn Reflect,
        live: &mut LiveMut<'_>,
        next: u64,
        scratch: &mut Scratch,
        texts: &mut u64,
    ) -> bool {
        let n = self.cells.len();
        scratch.key.clear();
        match &self.key {
            Some(field) => {
                if let Some(value) = walk(row, field) {
                    write_text(&mut scratch.key, value);
                }
            }
            None => {
                // Writing to a `String` cannot fail.
                let _ = write!(scratch.key, "{i}");
            }
        }
        let stored = self.rows(live).and_then(|list| list.keys.get(i));
        let mut changed = stored.map(String::as_str) != Some(scratch.key.as_str());
        if changed {
            if let Some(list) = self.rows_mut(live) {
                if let Some(key) = list.keys.get_mut(i) {
                    key.clone_from(&scratch.key);
                } else {
                    list.keys.push(scratch.key.clone());
                    list.values.resize(list.keys.len() * n, None);
                    list.stamps.push(next);
                }
            }
        }
        // Looked up again only after a write: a list is cells by the ten thousand.
        let mut list = self.rows(live);
        for (c, cell) in self.cells.iter().enumerate() {
            let shown = show(
                cell.kind,
                cell.format.as_deref(),
                cell.resolved.read_in(row),
                scratch,
            );
            let at = i * n + c;
            let stored = list.and_then(|list| list.values.get(at)?.as_ref());
            if unchanged(stored, shown, &scratch.text) {
                continue;
            }
            let written = self.rows_mut(live);
            if let Some(slot) = written.and_then(|list| list.values.get_mut(at)) {
                *texts += u64::from(store(slot, shown, &scratch.text));
            }
            list = self.rows(live);
            changed = true;
        }
        if changed {
            let list = self.rows_mut(live);
            if let Some(stamp) = list.and_then(|list| list.stamps.get_mut(i)) {
                *stamp = next;
            }
        }
        changed
    }
}
