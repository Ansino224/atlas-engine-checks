//! The simulation side of the game interface: the screens of a run, their bindings resolved at
//! load and read once per tick ([`UiModel::sync`]), and which screens are shown. The frame side
//! only ever sees a [`UiState`], a plain value, so a frame never reads a half-updated tick and
//! the same ticks give the same states on every machine.
//!
//! A state is three shared parts (the screens, the binding index, the live values), so taking
//! one is three reference counts; a tick that changed nothing keeps the same parts, and a frame
//! tells an unchanged state by identity ([`UiState::shares`]) instead of comparing documents.
//! The live values are shared per screen: a change while a frame holds the state copies the values
//! of its screen and no other, and the same identity tells the frame which screens changed.
//! Values sit in a `Vec` by binding index; a label's text is formatted into a kept buffer and
//! stored only when it differs, so an unchanged tick allocates nothing.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::Arc;

use atlas_core::{err, Resources, Result};
use atlas_ecs::World;
use atlas_reflect::{Reflect, Value};
use atlas_scene::UiScreen;

use crate::binding::{number, Resolved, UiSources};
use crate::document::{Element, ElementKind, UiDocument};
use crate::errors::SCREEN_CONFLICT;
use crate::list::{self, ListBinding, ListIndex, ListLive, ListRows};

/// What a bound element shows.
#[derive(Clone, Debug, PartialEq)]
pub enum BoundValue {
    /// The text of a label.
    Text(String),
    /// The filled part of a bar, `0..=1`.
    Fraction(f32),
}

/// One screen: its project path and its document.
#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    /// The project path of the document.
    pub path: String,
    /// The document.
    pub document: UiDocument,
}

/// Where the bound elements of a screen are: the joined key path to the place of the value.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct BindIndex {
    by_path: BTreeMap<String, usize>,
    lists: ListIndex,
}

impl BindIndex {
    /// What the element at the joined key path `path` shows.
    pub(crate) fn value<'a>(&self, live: &'a ScreenLive, path: &str) -> Option<&'a BoundValue> {
        live.values.get(*self.by_path.get(path)?)?.as_ref()
    }

    /// The rows of the list at the joined key path `path`.
    pub(crate) fn list<'a>(&'a self, live: &'a ScreenLive, path: &str) -> Option<ListRows<'a>> {
        self.lists.rows(&live.lists, path)
    }
}

/// What a load or a reload gives: the documents and where their bound elements are.
#[derive(Clone, Debug, Default)]
pub(crate) struct Loaded {
    pub(crate) screens: Arc<Vec<Screen>>,
    /// By screen.
    pub(crate) index: Arc<Vec<BindIndex>>,
}

/// The same load, told by identity.
impl PartialEq for Loaded {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.screens, &other.screens)
    }
}

/// The values of one screen.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ScreenLive {
    /// The rows of each list.
    pub(crate) lists: Vec<ListLive>,
    /// By binding; `None` until read, or when the binding cannot be read.
    values: Vec<Option<BoundValue>>,
}

/// What changes from tick to tick.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Live {
    pub(crate) visible: Vec<bool>,
    pub(crate) screens: Vec<Arc<ScreenLive>>,
}

/// The values of one screen in a state, copied by the first change when the state is shared.
pub(crate) struct LiveMut<'a> {
    live: &'a mut Arc<Live>,
    screen: usize,
}

impl LiveMut<'_> {
    pub(crate) fn get(&self) -> Option<&ScreenLive> {
        self.live.screens.get(self.screen).map(|s| &**s)
    }

    pub(crate) fn change(&mut self) -> Option<&mut ScreenLive> {
        let screens = &mut Arc::make_mut(self.live).screens;
        screens.get_mut(self.screen).map(Arc::make_mut)
    }
}

/// The interface as a frame draws it: the screens, which are shown and the bound values.
/// Cloning it shares its parts.
#[derive(Clone, Debug, Default)]
pub struct UiState {
    /// Grows each time a shown screen or a bound value changes (the view rebuilds only then).
    pub version: u64,
    pub(crate) loaded: Loaded,
    pub(crate) live: Arc<Live>,
}

impl PartialEq for UiState {
    /// The same version, screens and values (two runs of the same ticks give equal states).
    fn eq(&self, other: &Self) -> bool {
        self.version == other.version
            && (self.loaded == other.loaded || self.screens() == other.screens())
            && (Arc::ptr_eq(&self.live, &other.live) || self.live == other.live)
    }
}

impl UiState {
    /// The screens in path order.
    #[must_use]
    pub fn screens(&self) -> &[Screen] {
        &self.loaded.screens
    }

    /// Whether `other` is this very state: the same version of the same model, sharing its
    /// storage. Constant time; a frame uses it to skip work.
    #[must_use]
    pub fn shares(&self, other: &UiState) -> bool {
        // The version grows with every change of one model's values or visibility, so the
        // same screens at the same version are the same storage.
        self.version == other.version && self.loaded == other.loaded
    }

    /// Whether the screen called `name` is shown.
    #[must_use]
    pub fn visible(&self, name: &str) -> bool {
        self.index(name).is_some_and(|i| self.visible_at(i))
    }

    /// Whether the screen at `index` is shown.
    #[must_use]
    pub fn visible_at(&self, index: usize) -> bool {
        self.live.visible.get(index).copied().unwrap_or(false)
    }

    /// The top shown modal screen: the last in path order (the one drawn over the others)
    /// whose document is `modal`. Focus stays inside it; the action `ui_back` hides it.
    #[must_use]
    pub fn top_modal(&self) -> Option<&Screen> {
        self.screens()
            .iter()
            .enumerate()
            .rev()
            .find(|(i, s)| s.document.modal && self.visible_at(*i))
            .map(|(_, s)| s)
    }

    /// What the element at the key path `path` of the screen `name` shows now.
    #[must_use]
    pub fn value(&self, name: &str, path: &[&str]) -> Option<&BoundValue> {
        self.value_at(self.index(name)?, &path.join("/"))
    }

    /// The value of the element at the joined key path `path` of the screen at `index`.
    #[must_use]
    pub fn value_at(&self, index: usize, path: &str) -> Option<&BoundValue> {
        let live = self.live.screens.get(index)?;
        self.loaded.index.get(index)?.value(live, path)
    }

    /// The rows of the list at the key path `path` of the screen `name`.
    #[must_use]
    pub fn list(&self, name: &str, path: &[&str]) -> Option<ListRows<'_>> {
        self.list_at(self.index(name)?, &path.join("/"))
    }

    /// The rows of the list at the joined key path `path` of the screen at `index`.
    #[must_use]
    pub fn list_at(&self, index: usize, path: &str) -> Option<ListRows<'_>> {
        let live = self.live.screens.get(index)?;
        self.loaded.index.get(index)?.list(live, path)
    }

    /// The labels and buttons without a binding, outside the lists: the project path of the
    /// screen and the joined key path of each. Code may set their text
    /// ([`UiModel::set_texts`]).
    pub fn settable(&self) -> impl Iterator<Item = (&str, String)> {
        self.screens().iter().flat_map(|screen| {
            let mut elements = Vec::new();
            collect(&screen.document.elements, "", &mut elements);
            let free = elements.into_iter().filter(|(_, e)| is_settable(e));
            free.map(|(path, _)| (screen.path.as_str(), path))
        })
    }

    fn index(&self, name: &str) -> Option<usize> {
        self.screens().iter().position(|s| s.document.name == name)
    }
}

/// One bound element.
#[derive(Debug)]
struct Bound {
    screen: usize,
    /// The place of its value in the screen.
    at: usize,
    kind: ElementKind,
    /// The label's format split at each `{}` (the value goes between the parts).
    format: Option<Vec<String>>,
    resolved: Resolved,
}

/// A label or a button without a binding, whose text code may set.
#[derive(Debug)]
struct Settable {
    screen: usize,
    /// The place of its value in the screen.
    at: usize,
    /// Its joined key path.
    path: String,
}

/// The screens of a run and their bindings.
#[derive(Debug)]
pub struct UiModel {
    /// The entities whose `UiScreen` shows a screen (found at load), with the screen's index.
    shown_by: Vec<(atlas_ecs::Entity, usize)>,
    state: UiState,
    bound: Vec<Bound>,
    settable: Vec<Settable>,
    lists: Vec<ListBinding>,
    syncs: u64,
    text_writes: u64,
    scratch: Scratch,
}

/// Kept buffers of a sync: the text of a value, the formatted label and a row key.
#[derive(Debug, Default)]
pub(crate) struct Scratch {
    raw: String,
    pub(crate) text: String,
    pub(crate) key: String,
}

/// What a bound element shows after a read; the text of [`Shown::Text`] is in
/// [`Scratch::text`].
#[derive(Clone, Copy, Debug)]
pub(crate) enum Shown {
    /// The value cannot be read.
    Nothing,
    /// A label's text.
    Text,
    /// A bar's fill.
    Fraction(f32),
}

/// What an element of `kind` with the split `format` shows for `read`.
pub(crate) fn show(
    kind: ElementKind,
    format: Option<&[String]>,
    read: Option<(&dyn Reflect, Option<f64>)>,
    scratch: &mut Scratch,
) -> Shown {
    match (read, kind) {
        (None, _) => Shown::Nothing,
        (Some((value, max)), ElementKind::Bar) => Shown::Fraction(fraction(value, max)),
        (Some((value, _)), _) => {
            scratch.raw.clear();
            write_text(&mut scratch.raw, value);
            scratch.text.clear();
            match format {
                Some(parts) => {
                    for (k, part) in parts.iter().enumerate() {
                        if k > 0 {
                            scratch.text.push_str(&scratch.raw);
                        }
                        scratch.text.push_str(part);
                    }
                }
                None => scratch.text.push_str(&scratch.raw),
            }
            Shown::Text
        }
    }
}

/// Whether `stored` already shows `shown` (`text` for a label).
pub(crate) fn unchanged(stored: Option<&BoundValue>, shown: Shown, text: &str) -> bool {
    match (stored, shown) {
        (None, Shown::Nothing) => true,
        (Some(BoundValue::Text(t)), Shown::Text) => t == text,
        (Some(BoundValue::Fraction(f)), Shown::Fraction(g)) => f.to_bits() == g.to_bits(),
        _ => false,
    }
}

/// Stores `shown` in `slot`, reusing a stored text's memory; whether a text was stored.
pub(crate) fn store(slot: &mut Option<BoundValue>, shown: Shown, text: &str) -> bool {
    let (value, wrote) = match shown {
        Shown::Nothing => (None, false),
        Shown::Fraction(f) => (Some(BoundValue::Fraction(f)), false),
        Shown::Text => match slot.take() {
            Some(BoundValue::Text(mut t)) => {
                t.clear();
                t.push_str(text);
                (Some(BoundValue::Text(t)), true)
            }
            _ => (Some(BoundValue::Text(text.to_owned())), true),
        },
    };
    *slot = value;
    wrote
}

/// Whether code may set the text of `e`: a label or a button that shows no value.
fn is_settable(e: &Element) -> bool {
    e.bind.is_none() && matches!(e.kind, ElementKind::Label | ElementKind::Button)
}

/// The bound elements outside lists (a list's own binding and its template are read by the
/// list), and the labels and buttons that show no value.
fn collect(list: &[Element], prefix: &str, out: &mut Vec<(String, Element)>) {
    for e in list {
        let path = if prefix.is_empty() {
            e.key.clone()
        } else {
            format!("{prefix}/{}", e.key)
        };
        if (e.bind.is_some() && e.kind != ElementKind::List) || is_settable(e) {
            out.push((path.clone(), e.clone()));
        }
        collect(&e.children, &path, out);
    }
}

/// Writes the text of a reflected value in a label to `out`: whole numbers without a fraction,
/// others with two decimals, text as it is.
pub(crate) fn write_text(out: &mut String, value: &dyn Reflect) {
    if let Some(s) = value.as_any().downcast_ref::<String>() {
        out.push_str(s);
        return;
    }
    // Writing to a `String` cannot fail.
    let _ = match value.to_value() {
        Value::Str(s) => {
            out.push_str(&s);
            Ok(())
        }
        Value::Bool(b) => write!(out, "{b}"),
        Value::Int(i) => write!(out, "{i}"),
        Value::UInt(u) => write!(out, "{u}"),
        Value::Float(f) if f.fract() == 0.0 && f.abs() < 1.0e15 => write!(out, "{f:.0}"),
        Value::Float(f) => write!(out, "{f:.2}"),
        Value::Null | Value::List(_) | Value::Struct(_) => Ok(()),
    };
}

/// The filled part of a bar for `value` out of `max` (1 without one), `0..=1`.
fn fraction(value: &dyn Reflect, max: Option<f64>) -> f32 {
    let v = number(&value.to_value()).unwrap_or(0.0);
    let max = max.unwrap_or(1.0);
    let f = if max > 0.0 {
        (v / max).clamp(0.0, 1.0)
    } else {
        0.0
    };
    f as f32
}

/// Checks that the screens of a run have a name each and one reference size.
///
/// # Errors
/// `ATL-UIR-0003` naming the first two that do not go together.
fn check_together(screens: &[(String, UiDocument)]) -> Result<()> {
    for (i, (path, doc)) in screens.iter().enumerate() {
        for (other, o) in &screens[..i] {
            let reason = if o.name == doc.name {
                format!("both are called `{}`", doc.name)
            } else if o.reference.map(f32::to_bits) != doc.reference.map(f32::to_bits) {
                "their reference sizes differ".to_owned()
            } else {
                continue;
            };
            return Err(err!(
                SCREEN_CONFLICT,
                first = other,
                second = path,
                reason = reason
            ));
        }
    }
    Ok(())
}

impl UiModel {
    /// The screens `screens` (project path, document), sorted by path, with their bindings
    /// resolved against `sources` and `world`. Every screen is shown until a `UiScreen`
    /// component or [`UiModel::set_visible`] says otherwise; values are empty until the first
    /// [`UiModel::sync`].
    ///
    /// # Errors
    /// `ATL-UIR-0003` when two documents share a name or differ in reference size;
    /// `ATL-UIR-0002` for a binding that does not resolve.
    pub fn load(
        mut screens: Vec<(String, UiDocument)>,
        sources: &UiSources,
        world: &World,
    ) -> Result<Self> {
        screens.sort_by(|a, b| a.0.cmp(&b.0));
        check_together(&screens)?;
        let mut bound = Vec::new();
        let mut settable = Vec::new();
        let mut lists = Vec::new();
        let mut index = Vec::with_capacity(screens.len());
        let mut live = Live {
            visible: vec![true; screens.len()],
            screens: Vec::with_capacity(screens.len()),
        };
        for (screen, (path, doc)) in screens.iter().enumerate() {
            let mut elements = Vec::new();
            collect(&doc.elements, "", &mut elements);
            let mut by_path = BTreeMap::new();
            for (key_path, element) in elements {
                let at = by_path.len();
                by_path.insert(key_path.clone(), at);
                let Some(spec) = &element.bind else {
                    settable.push(Settable {
                        screen,
                        at,
                        path: key_path,
                    });
                    continue;
                };
                bound.push(Bound {
                    screen,
                    at,
                    kind: element.kind,
                    format: element
                        .format
                        .as_deref()
                        .map(|f| f.split("{}").map(str::to_owned).collect()),
                    resolved: Resolved::new(spec, path, sources, world)?,
                });
            }
            let mut lists_index = ListIndex::default();
            list::load(
                screen,
                path,
                &doc.elements,
                "",
                sources,
                world,
                &mut lists,
                &mut lists_index,
            )?;
            live.screens.push(Arc::new(ScreenLive {
                lists: vec![ListLive::default(); lists_index.len()],
                values: vec![None; by_path.len()],
            }));
            index.push(BindIndex {
                by_path,
                lists: lists_index,
            });
        }
        let screens: Vec<Screen> = screens
            .into_iter()
            .map(|(path, document)| Screen { path, document })
            .collect();
        let shown_by = world
            .iter_entities()
            .filter_map(|entity| {
                let screen = world.get::<UiScreen>(entity)?;
                let i = screens.iter().position(|s| s.path == screen.document)?;
                Some((entity, i))
            })
            .collect();
        Ok(Self {
            shown_by,
            state: UiState {
                version: 0,
                loaded: Loaded {
                    screens: Arc::new(screens),
                    index: Arc::new(index),
                },
                live: Arc::new(live),
            },
            bound,
            settable,
            lists,
            syncs: 0,
            text_writes: 0,
            scratch: Scratch::default(),
        })
    }

    /// Reads the shown screens (the `UiScreen` components of `world`) and every binding (a game
    /// value through [`UiSources::values`]): once per tick, after the tick. Returns whether
    /// anything changed (the version grew).
    pub fn sync(&mut self, sources: &UiSources, world: &World, resources: &Resources) -> bool {
        self.syncs += 1;
        let next = self.state.version + 1;
        let mut changed = false;
        for (entity, i) in &self.shown_by {
            let Some(screen) = world.get::<UiScreen>(*entity) else {
                continue;
            };
            if self.state.live.visible.get(*i) != Some(&screen.visible) {
                let live = Arc::make_mut(&mut self.state.live);
                if let Some(v) = live.visible.get_mut(*i) {
                    *v = screen.visible;
                }
                changed = true;
            }
        }
        for b in &self.bound {
            let value;
            let read = if b.resolved.is_value() {
                value = b.resolved.game_value(sources, resources);
                value.as_ref().map(|(v, max)| (v.reflect(), *max))
            } else {
                b.resolved.read(sources, world, resources)
            };
            let shown = show(b.kind, b.format.as_deref(), read, &mut self.scratch);
            let mut live = LiveMut {
                live: &mut self.state.live,
                screen: b.screen,
            };
            let stored = live.get().and_then(|l| l.values.get(b.at)?.as_ref());
            if unchanged(stored, shown, &self.scratch.text) {
                continue;
            }
            if let Some(slot) = live.change().and_then(|l| l.values.get_mut(b.at)) {
                self.text_writes += u64::from(store(slot, shown, &self.scratch.text));
            }
            changed = true;
        }
        for list in &self.lists {
            let mut live = LiveMut {
                live: &mut self.state.live,
                screen: list.screen,
            };
            let scratch = &mut self.scratch;
            let texts = &mut self.text_writes;
            changed |= list.sync(sources, world, resources, &mut live, next, scratch, texts);
        }
        if changed {
            self.state.version = next;
        }
        changed
    }

    /// Gives every label and button without a binding the text `given` says for the entity whose
    /// `UiScreen` shows its screen and for its joined key path, or its document's text again for
    /// `None`. Returns whether anything changed (the version grew).
    pub fn set_texts<'a>(
        &mut self,
        given: impl Fn(atlas_ecs::Entity, &str) -> Option<&'a str>,
    ) -> bool {
        let mut changed = false;
        for of in &self.settable {
            let mut shown_by = self.shown_by.iter().filter(|(_, i)| *i == of.screen);
            let text = shown_by.find_map(|(entity, _)| given(*entity, &of.path));
            let mut live = LiveMut {
                live: &mut self.state.live,
                screen: of.screen,
            };
            let stored = live.get().and_then(|l| l.values.get(of.at)?.as_ref());
            let shown = text.map_or(Shown::Nothing, |_| Shown::Text);
            let text = text.unwrap_or_default();
            if unchanged(stored, shown, text) {
                continue;
            }
            if let Some(slot) = live.change().and_then(|l| l.values.get_mut(of.at)) {
                self.text_writes += u64::from(store(slot, shown, text));
            }
            changed = true;
        }
        self.state.version += u64::from(changed);
        changed
    }

    /// Live reload: these screens with the document at `path` replaced by `document`, its
    /// bindings resolved again; every screen keeps whether it is shown, and the version moves
    /// on, so a frame rebuilds. On an error (a binding that does not resolve, a name taken by
    /// another screen) nothing changes and the caller keeps this model. Values are empty until
    /// the next [`UiModel::sync`].
    ///
    /// # Errors
    /// As [`UiModel::load`]; `ATL-UIR-0003` also when no screen has the path `path`.
    pub fn with_screen(
        &self,
        path: &str,
        document: UiDocument,
        sources: &UiSources,
        world: &World,
    ) -> Result<Self> {
        if !self.state.screens().iter().any(|s| s.path == path) {
            return Err(err!(
                SCREEN_CONFLICT,
                first = path,
                second = path,
                reason = "no screen of the run has this path"
            ));
        }
        let mut document = Some(document);
        let screens = self
            .state
            .screens()
            .iter()
            .map(|s| {
                let doc = match document.take_if(|_| s.path == path) {
                    Some(new) => new,
                    None => s.document.clone(),
                };
                (s.path.clone(), doc)
            })
            .collect();
        let mut next = Self::load(screens, sources, world)?;
        let live = Arc::make_mut(&mut next.state.live);
        for (i, screen) in next.state.loaded.screens.iter().enumerate() {
            let before = self
                .state
                .screens()
                .iter()
                .position(|s| s.path == screen.path);
            if let (Some(v), Some(b)) = (live.visible.get_mut(i), before) {
                *v = self.state.visible_at(b);
            }
        }
        next.state.version = self.state.version + 1;
        next.syncs = self.syncs;
        next.text_writes = self.text_writes;
        Ok(next)
    }

    /// Shows or hides the screen called `name`; `false` when there is none.
    pub fn set_visible(&mut self, name: &str, visible: bool) -> bool {
        let Some(i) = self.state.index(name) else {
            return false;
        };
        if self.state.visible_at(i) != visible {
            if let Some(v) = Arc::make_mut(&mut self.state.live).visible.get_mut(i) {
                *v = visible;
            }
            self.state.version += 1;
        }
        true
    }

    /// The project path of the screen called `name`.
    #[must_use]
    pub fn path_of(&self, name: &str) -> Option<&str> {
        let i = self.state.index(name)?;
        Some(&self.state.screens()[i].path)
    }

    /// The state a frame draws (it shares its storage with the model: no copy).
    #[must_use]
    pub fn state(&self) -> UiState {
        self.state.clone()
    }

    /// How many times the bindings were read.
    #[must_use]
    pub fn syncs(&self) -> u64 {
        self.syncs
    }

    /// How many label texts were stored since load: a tick that changes no label stores none.
    #[must_use]
    pub fn text_writes(&self) -> u64 {
        self.text_writes
    }
}
