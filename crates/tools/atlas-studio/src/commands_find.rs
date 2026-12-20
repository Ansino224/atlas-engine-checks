//! The palette's search over both registries, and the Keyboard Shortcuts list (FB-4): every
//! registered key, from the binding table, found by a word of the command's name.

use super::{
    runs_without_arguments, Availability, BTreeMap, BindingTable, Catalog, CommandCatalog, Context,
    Detail, Dispatcher, Intents, Layer, Shared, Value, ACCENT, ENTITY_RESULT, ENTITY_SHOW,
    FOLDER_CHOOSE, LANG, LAYOUT_APPLY, LAYOUT_REMOVE, OPEN, PANEL_ACTIVATE, PANEL_MOVE, PLAY_SCALE,
    PLAY_TARGET, PROJECT_NEW, QUIT, SPACE_SET, THEME, TOGGLE_PANEL, VERSION_RESTORE, ZOOM_IN,
    ZOOM_OUT, ZOOM_RESET,
};

/// The call of a result of the palette: a command, or the entity it shows.
#[must_use]
pub fn result_call(result: &str) -> (String, Value) {
    use crate::project::{obj, text};
    match result.strip_prefix(ENTITY_RESULT) {
        Some(id) => (ENTITY_SHOW.to_owned(), obj(&[("id", text(id))])),
        None => (result.to_owned(), obj(&[])),
    }
}

/// Commands that do nothing without arguments only a menu or an agent gives: no results.
const NEED_ARGUMENTS: [&str; 10] = [
    ENTITY_SHOW,
    LAYOUT_APPLY,
    LAYOUT_REMOVE,
    PANEL_ACTIVATE,
    PANEL_MOVE,
    PLAY_TARGET,
    SPACE_SET,
    TOGGLE_PANEL,
    VERSION_RESTORE,
    PLAY_SCALE,
]; // fixed: the commands that read `{..}` of their description

/// The commands that work in the Hub, with no project open and nothing chosen beside them: there
/// the palette lists only these (hub.md section 11.4).
pub const HUB: [&str; 10] = [
    PROJECT_NEW,
    OPEN,
    FOLDER_CHOOSE,
    THEME,
    LANG,
    ACCENT,
    ZOOM_IN,
    ZOOM_OUT,
    ZOOM_RESET,
    QUIT,
]; // fixed: hub.md 11.4, what works without a project

/// The palette's search: the available commands whose title in the shown language holds every
/// word, the entities of the open scene whose name does, then the commands whose id or summary
/// does, best first. With no words, the commands. With no project, only the [`HUB`] commands. A
/// project command is offered only when it [runs without arguments](runs_without_arguments).
#[must_use]
pub fn find(
    studio: &Dispatcher<Intents>,
    shared: &Shared,
    catalog: &Catalog,
    ctx: &Context,
    query: &str,
    limit: usize,
) -> Vec<String> {
    let query = query.trim().to_lowercase();
    let mut hits: Vec<(u32, String)> = Vec::new();
    let offered = |id: &str| {
        let hub = shared.project.is_some() || HUB.contains(&id);
        let project = shared
            .project
            .as_ref()
            .and_then(|p| p.dispatcher().spec(id));
        hub && !NEED_ARGUMENTS.contains(&id)
            && project.is_none_or(runs_without_arguments)
            && catalog.availability(id, ctx) == Availability::Enabled
    };
    let mut add = |rank: u32, id: String| {
        if offered(&id) {
            hits.push((rank, id));
        }
    };
    for (i, h) in studio
        .find(&query, Detail::Names, usize::MAX)
        .into_iter()
        .enumerate()
    {
        add(u32::try_from(i).unwrap_or(u32::MAX), h.id);
    }
    if let Some(p) = &*shared.project {
        for (i, h) in p
            .dispatcher()
            .find(&query, Detail::Names, usize::MAX)
            .into_iter()
            .enumerate()
        {
            add(u32::try_from(i).unwrap_or(u32::MAX), h.id);
        }
    }
    hits.sort();
    let holds = |text: &str| {
        let text = text.to_lowercase();
        !query.is_empty() && query.split_whitespace().all(|w| text.contains(w))
    };
    let mut found: Vec<String> = Vec::new();
    for id in catalog.ids() {
        let Some(info) = catalog.info(id) else {
            continue;
        };
        if holds(&shared.text(&info.title_key, &[])) && offered(id) {
            found.push(id.to_owned());
        }
    }
    let scene = shared.project.as_ref().and_then(|p| p.scene());
    let entities = scene.map_or(&[][..], |s| s.entities());
    let named = entities
        .iter()
        .filter(|e| e.name.as_deref().is_some_and(holds))
        .map(|e| format!("{ENTITY_RESULT}{}", e.id));
    found.extend(named);
    for (_, id) in hits {
        if !found.contains(&id) {
            found.push(id);
        }
    }
    found.truncate(limit);
    found
}

/// One row of the Keyboard Shortcuts list: a command and every key bound to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortcutRow {
    /// The command id.
    pub command: String,
    /// Its name in the shown language.
    pub title: String,
    /// Its keys, as the binding table writes them.
    pub keys: Vec<String>,
}

/// The Keyboard Shortcuts list (Help > Keyboard Shortcuts, FB-4): one row per command of the
/// default layer of `table` with every key it has, so a new command shows with no page written
/// by hand. A `query` keeps the rows whose name, id or keys hold every word; sorted by name.
#[must_use]
pub fn shortcut_rows(
    table: &BindingTable,
    title: &dyn Fn(&str) -> String,
    query: &str,
) -> Vec<ShortcutRow> {
    let mut keys: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for b in table.entries() {
        if b.layer == Layer::Default && !b.remove {
            let row = keys.entry(&b.command).or_default();
            let key = b.sequence.to_string();
            if !row.contains(&key) {
                row.push(key);
            }
        }
    }
    let query = query.trim().to_lowercase();
    let mut rows: Vec<ShortcutRow> = keys
        .into_iter()
        .map(|(command, keys)| ShortcutRow {
            title: title(command),
            command: command.to_owned(),
            keys,
        })
        .filter(|r| {
            let text = format!("{} {} {}", r.title, r.command, r.keys.join(" ")).to_lowercase();
            query.split_whitespace().all(|w| text.contains(w))
        })
        .collect();
    rows.sort_by(|a, b| {
        (a.title.to_lowercase(), &a.command).cmp(&(b.title.to_lowercase(), &b.command))
    });
    rows
}
