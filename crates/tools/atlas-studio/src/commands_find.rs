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

/// `text` as the search compares it: in lower case and with no accents, so what is typed without
/// them finds a name that has them, and the other way round.
fn folded(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c)) // the marks of a name stored in parts
        .map(|c| match c {
            '\u{e0}'..='\u{e5}' => 'a',
            '\u{e7}' => 'c',
            '\u{e8}'..='\u{eb}' => 'e',
            '\u{ec}'..='\u{ef}' => 'i',
            '\u{f1}' => 'n',
            '\u{f2}'..='\u{f6}' => 'o',
            '\u{f9}'..='\u{fc}' => 'u',
            '\u{fd}' | '\u{ff}' => 'y',
            c => c,
        })
        .collect()
}

/// How well `text` answers the [`folded`] words: 0 when each starts a word of it, 1 when it only
/// holds them, none when it lacks one or there are no words.
fn rank(text: &str, words: &[&str]) -> Option<u8> {
    let text = folded(text);
    if words.is_empty() || !words.iter().all(|w| text.contains(w)) {
        return None;
    }
    let starts = |w: &&str| {
        text.split(|c: char| !c.is_alphanumeric())
            .any(|t| t.starts_with(w))
    };
    Some(u8::from(!words.iter().all(starts)))
}

/// The palette's search: the available commands whose title in the shown language holds every
/// word and the entities of the open scene whose name does, those where the words start a word
/// first, then the commands whose id or summary does, best first. Accents and case
/// count for nothing. With no words, the commands. With no project, only the [`HUB`] commands. A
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
    let query = folded(query.trim());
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
    let words: Vec<&str> = query.split_whitespace().collect();
    let mut named: Vec<(u8, String)> = Vec::new();
    for id in catalog.ids() {
        let Some(info) = catalog.info(id) else {
            continue;
        };
        if let Some(rank) = rank(&shared.text(&info.title_key, &[]), &words) {
            if offered(id) {
                named.push((rank, id.to_owned()));
            }
        }
    }
    let scene = shared.project.as_ref().and_then(|p| p.scene());
    let entities = scene.map_or(&[][..], |s| s.entities());
    named.extend(entities.iter().filter_map(|e| {
        let rank = rank(e.name.as_deref()?, &words)?;
        Some((rank, format!("{ENTITY_RESULT}{}", e.id)))
    }));
    // The sort is stable: of one rank the commands stay before the entities.
    named.sort_by_key(|(rank, _)| *rank);
    let mut found: Vec<String> = named.into_iter().map(|(_, id)| id).collect();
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
    let query = folded(query.trim());
    let mut rows: Vec<ShortcutRow> = keys
        .into_iter()
        .map(|(command, keys)| ShortcutRow {
            title: title(command),
            command: command.to_owned(),
            keys,
        })
        .filter(|r| {
            let text = folded(&format!("{} {} {}", r.title, r.command, r.keys.join(" ")));
            query.split_whitespace().all(|w| text.contains(w))
        })
        .collect();
    rows.sort_by(|a, b| {
        (a.title.to_lowercase(), &a.command).cmp(&(b.title.to_lowercase(), &b.command))
    });
    rows
}
