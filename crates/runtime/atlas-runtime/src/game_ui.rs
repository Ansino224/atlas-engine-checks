//! The game interface of a project run (feature `game-ui`, `atlas-ui-runtime`).
//!
//! At load, the documents the scene's `UiScreen` entities name are read and their bindings
//! resolved against the run's reflected components, the resources the project registers with
//! [`Project::ui_resource`] and the entities by scene id; a run whose scene has no `UiScreen`
//! has no interface and no extra work. Each tick:
//!
//! 1. the commands of the buttons clicked since the last tick ([`ProjectRun::ui_press`]) join
//!    the tick's input as actions pressed for that tick (an event `start` is the action
//!    `ui:start`), before the input is recorded, so a replay sees them; the tick's interface
//!    moves (`ui_up`, `ui_down`, `ui_left`, `ui_right`, `ui_accept`) are kept for the view
//!    ([`ProjectRun::ui_take_nav`]) and `ui_back` hides the top shown modal screen;
//! 2. the systems and scripts run (a script reads `ui_event("start")` and calls
//!    `ui_show`/`ui_hide`, which set the `visible` of the screen's `UiScreen` components);
//! 3. the bindings and the shown screens are read once into the state a frame draws
//!    ([`ProjectRun::ui_state`]); a `value` binding reads the run's [`GameState`] (GS-1b), so
//!    a label shows what a script set in the tick before.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use atlas_core::{Resources, Result};
use atlas_ecs::{Entity, World};
use atlas_image::Image;
use atlas_input::TickInput;
use atlas_reflect::{Describe, TypeRegistry, Value};
use atlas_scene::{view_name, UiScreen};
use atlas_script::{GameValue, UiScreens};
use atlas_sim::Simulation;
use atlas_ui_runtime::{
    parse_document, picture_files, text_for, Element, GameUiView, Screen, UiDocument, UiImages,
    UiModel, UiNav, UiSources, UiState,
};

use crate::content::{read_text, ContentSource};
use crate::game_state::GameState;
use crate::project::{InputFeed, Project, ProjectRun, SceneId};

/// The action that hides the top shown modal screen (one of `atlas_project::UI_ACTIONS`).
pub(crate) const UI_BACK: &str = "ui_back"; // fixed: the back action of GUI1-2

/// Registers a resource for the interface's bindings.
pub(crate) type UiResource = fn(&mut UiSources) -> Result<()>;

/// What a script names of the interface.
#[derive(Debug, Default)]
pub(crate) struct ScreenNames {
    /// The screens: document name to project path.
    paths: BTreeMap<String, String>,
    /// The labels and buttons without a binding, by key and by key path: the document (by path)
    /// and the key path of each.
    texts: BTreeMap<String, BTreeSet<(String, String)>>,
}

impl ScreenNames {
    fn of(state: &UiState) -> Self {
        let mut names = Self::default();
        for screen in state.screens() {
            let (name, path) = (screen.document.name.clone(), screen.path.clone());
            names.paths.insert(name, path);
        }
        for (screen, element) in state.settable() {
            let key = element.rsplit('/').next().unwrap_or_default();
            for name in [key, &element] {
                let at = (screen.to_owned(), element.clone());
                names.texts.entry(name.to_owned()).or_default().insert(at);
            }
        }
        names
    }
}

/// The texts scripts gave to labels and buttons of the screen of this entity (`ui_set_text`):
/// part of the world, so a save, a restart and a replay carry them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ScreenTexts {
    /// In the order they were first given one.
    texts: Vec<ScreenText>,
}
atlas_reflect::reflect!(ScreenTexts: Persisted {
    texts: Vec<ScreenText> [default(Vec::<ScreenText>::new())]
});

/// The text of a label or a button.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ScreenText {
    /// Its key path in the document.
    element: String,
    text: String,
}
atlas_reflect::reflect!(ScreenText: Persisted {
    element: String,
    text: String
});

/// The interface of a run.
pub(crate) struct RunUi {
    model: UiModel,
    sources: UiSources,
    pending: Vec<String>,
    /// The interface moves of the ticks the view has not taken yet.
    nav: Vec<UiNav>,
    names: Arc<ScreenNames>,
    /// The pictures of the image elements, read at load.
    images: UiImages,
    /// The bytes of the interface font (the first screen's theme), read at load.
    font: Option<Vec<u8>>,
    /// What could not be read (a picture, the font), as warning lines.
    warnings: Vec<String>,
}

/// The font and the pictures of an interface.
pub(crate) struct UiParts {
    font: Option<Vec<u8>>,
    images: UiImages,
}

impl UiParts {
    /// The view that draws it.
    ///
    /// # Errors
    /// The font does not load.
    pub(crate) fn view(self) -> Result<GameUiView> {
        let text = text_for(self.font)?;
        Ok(GameUiView::new(text).with_images(self.images))
    }
}

impl RunUi {
    /// The screens by name, for the scripts' `ui_show` and `ui_hide`.
    pub(crate) fn names(&self) -> Arc<ScreenNames> {
        Arc::clone(&self.names)
    }

    /// The warning lines of the load.
    pub(crate) fn warnings(&self) -> Vec<String> {
        self.warnings.clone()
    }
}

/// The font file the first screen's theme names, or a warning line when it cannot be read.
fn read_font(source: &dyn ContentSource, model: &UiModel) -> (Option<Vec<u8>>, Option<String>) {
    let state = model.state();
    let Some(path) = state
        .screens()
        .first()
        .and_then(|s| s.document.theme.font.clone())
    else {
        return (None, None);
    };
    match source.read(&path) {
        Ok(bytes) => (Some(bytes), None),
        Err(e) => (
            None,
            Some(format!(
                "atlas run: warning: the interface font {path} cannot be read ({e}): text uses the built-in placeholder font"
            )),
        ),
    }
}

/// The pictures the image elements of `screens` name, read as PNG files of `source`; a picture
/// that cannot be read is left out with a warning line (its element draws nothing), as
/// `UiImages::load` reads them from a folder.
fn read_images(source: &dyn ContentSource, screens: &[Screen]) -> (UiImages, Vec<String>) {
    let mut images = UiImages::new();
    let mut warnings = Vec::new();
    for name in picture_files(screens) {
        let read = source
            .read(&name)
            .map_err(|e| e.to_string())
            .and_then(|bytes| Image::from_png(&bytes).map_err(|e| e.to_string()))
            .and_then(|image| {
                let (w, h) = (image.width(), image.height());
                images
                    .insert(&name, w, h, image.rgba().to_vec())
                    .map_err(|e| e.to_string())
            });
        if let Err(reason) = read {
            warnings.push(format!(
                "atlas run: warning: the interface picture {name} is not shown: {reason}"
            ));
        }
    }
    (images, warnings)
}

/// Checks that every view texture (`view:<name>`) the elements of the document at `path` show is
/// one a camera of `world` draws into.
///
/// # Errors
/// `ATL-SCENE-0024` naming the element by its key path.
fn check_views(world: &World, path: &str, document: &UiDocument) -> Result<()> {
    fn shown(list: &[Element], at: &str, out: &mut Vec<(String, String)>) {
        for e in list {
            let key = format!("{at}{}", e.key);
            if let Some(view) = e.image.as_deref().and_then(view_name) {
                out.push((key.clone(), view.to_owned()));
            }
            shown(&e.children, &format!("{key}/"), out);
        }
    }
    let mut views = Vec::new();
    shown(&document.elements, "", &mut views);
    if views.is_empty() {
        return Ok(());
    }
    let known = crate::view_textures::names(world);
    for (key, view) in views {
        let owner = format!("The element `{key}` of `{path}`");
        crate::view_textures::check_name(&owner, &view, known.iter())?;
    }
    Ok(())
}

impl Project {
    /// Lets the interface's bindings read the resource `T` by its reflected name (a label bound
    /// to `{ resource: "Score", field: "points" }`). The resource is read once per tick, after
    /// the tick; until a system inserts it, what is bound to it shows nothing.
    pub fn ui_resource<T: Describe>(&mut self) -> &mut Self {
        self.ui_resources.push(UiSources::resource::<T>);
        self
    }
}

/// A game value of the run for a `value` binding (GS-1b): a number as `Value::Float`, a flag as
/// `Value::Bool`; `None` when no script set it.
fn game_value(resources: &Resources, name: &str) -> Option<Value> {
    match resources.get::<GameState>()?.value(name)? {
        GameValue::Number(n) => Some(Value::Float(n)),
        GameValue::Bool(b) => Some(Value::Bool(b)),
    }
}

/// The interface of the scene in `sim`: `None` when no entity has a `UiScreen`.
///
/// # Errors
/// `ATL-PROJECT-0005` when a document cannot be read; `ATL-SCENE-0024` for a view texture no
/// camera draws into; the refusals of
/// `atlas_ui_runtime::parse_document` and `UiModel::load` (`ATL-UIR-*`).
pub(crate) fn load(
    source: &dyn ContentSource,
    sim: &Simulation,
    types: Arc<TypeRegistry>,
    resources: &[UiResource],
) -> Result<Option<RunUi>> {
    let world = &sim.world;
    let paths: BTreeSet<String> = world
        .iter_entities()
        .filter_map(|e| world.get::<UiScreen>(e).map(|s| s.document.clone()))
        .collect();
    if paths.is_empty() {
        return Ok(None);
    }
    let mut screens = Vec::with_capacity(paths.len());
    for path in paths {
        let text = read_text(source, &path)?;
        let document = parse_document(&path, &text)?;
        check_views(world, &path, &document)?;
        screens.push((path, document));
    }
    let mut sources = UiSources::new(types);
    sources.values(game_value);
    for register in resources {
        register(&mut sources)?;
    }
    for entity in world.iter_entities() {
        if let Some(id) = world.get::<SceneId>(entity) {
            sources.entity(&id.0, entity);
        }
    }
    let mut model = UiModel::load(screens, &sources, world)?;
    model.sync(&sources, world, &sim.resources);
    let (images, mut warnings) = read_images(source, model.state().screens());
    let (font, font_warning) = read_font(source, &model);
    warnings.extend(font_warning);
    let names = ScreenNames::of(&model.state());
    Ok(Some(RunUi {
        model,
        sources,
        pending: Vec::new(),
        nav: Vec::new(),
        names: Arc::new(names),
        images,
        font,
        warnings,
    }))
}

/// Whether the run's interface shows the document at `path` (feature `live-reload`).
#[cfg(feature = "live-reload")]
pub(crate) fn shows(run: &ProjectRun, path: &str) -> bool {
    run.ui
        .as_ref()
        .is_some_and(|ui| ui.names.paths.values().any(|p| p == path))
}

/// Live reload: the screen at `path` becomes `document`, its bindings resolved again against the
/// run's world; on an error the interface stays as it was.
///
/// # Errors
/// The refusals of `UiModel::with_screen` (`ATL-UIR-*`); `ATL-SCENE-0024` as [`load`].
#[cfg(feature = "live-reload")]
pub(crate) fn reload_screen(
    run: &mut ProjectRun,
    path: &str,
    document: atlas_ui_runtime::UiDocument,
) -> Result<()> {
    let Some(ui) = run.ui.as_mut() else {
        return Ok(());
    };
    let sim = run.host.sim();
    check_views(&sim.world, path, &document)?;
    let mut model = ui
        .model
        .with_screen(path, document, &ui.sources, &sim.world)?;
    model.sync(&ui.sources, &sim.world, &sim.resources);
    ui.model = model;
    Ok(())
}

/// The input of a tick with the commands of the clicks since the last tick, each an action
/// pressed and released in that tick (a replayed run takes its recorded input as it is). The
/// tick's interface moves (`ui_up` and the others, [`UiNav`]) are kept for the view, and
/// `ui_back` hides the top shown modal screen before the tick runs: both come from the tick's
/// input, recorded or replayed, so a replay moves focus and closes screens as the run did.
pub(crate) fn with_presses(run: &mut ProjectRun, mut input: TickInput) -> TickInput {
    let live = matches!(run.input, InputFeed::Live(_));
    let Some(ui) = run.ui.as_mut() else {
        return input;
    };
    for command in std::mem::take(&mut ui.pending) {
        if !live {
            continue;
        }
        let sample = input.actions.entry(command).or_default();
        sample.value = sample.value.max(1.0);
        sample.pressed = true;
        sample.released = true;
    }
    for nav in UiNav::ALL {
        let sample = input.action(nav.action());
        // The defaults bind the stick by half axes (never negative); a project's own whole-axis
        // binding of the opposite direction presses with a negative value.
        if sample.pressed && sample.value >= 0.0 {
            ui.nav.push(nav);
        }
    }
    let back = input
        .pressed(UI_BACK)
        .then(|| ui.model.state().top_modal().map(|s| s.path.clone()))
        .flatten();
    if let Some(path) = back {
        let world = &mut run.host.sim_mut().world;
        let entities: Vec<_> = world.iter_entities().collect();
        for entity in entities {
            if let Some(screen) = world.get_mut::<UiScreen>(entity) {
                if screen.document == path {
                    screen.visible = false;
                }
            }
        }
    }
    input
}

/// Reads the bindings, the shown screens and the texts of the scripts after a tick.
pub(crate) fn after_tick(run: &mut ProjectRun) {
    let Some(ui) = run.ui.as_mut() else { return };
    let sim = run.host.sim();
    ui.model.sync(&ui.sources, &sim.world, &sim.resources);
    let world = &sim.world;
    ui.model.set_texts(|entity, element| {
        let given = &world.get::<ScreenTexts>(entity)?.texts;
        let text = given.iter().find(|t| t.element == element)?;
        Some(text.text.as_str())
    });
}

/// The screens a script shows and hides in one tick: the requests of the calls that ended
/// well, applied after the script ran.
pub(crate) struct ScreenRequests<'a> {
    names: &'a ScreenNames,
    asked: RefCell<Vec<(String, bool)>>,
    texts: RefCell<Vec<(String, String)>>,
    /// The documents (by path) a `UiScreen` shows, as the world had them when the script
    /// started, with what the calls that ended well since then set (`ui_shown`).
    shown: RefCell<BTreeMap<String, bool>>,
}

impl<'a> ScreenRequests<'a> {
    /// The requests of one script's run over `world`, for the interface with `names`.
    pub(crate) fn new(names: &'a ScreenNames, world: &mut atlas_ecs::World) -> Self {
        let mut shown = BTreeMap::new();
        let _ = world.for_each::<(&UiScreen,)>(|_, (screen,)| {
            let visible = shown.entry(screen.document.clone()).or_insert(false);
            *visible |= screen.visible;
        });
        Self {
            names,
            asked: RefCell::default(),
            texts: RefCell::default(),
            shown: RefCell::new(shown),
        }
    }

    /// Sets the `visible` of the `UiScreen` components of each screen asked and the texts of its
    /// labels, in call order.
    pub(crate) fn apply(self, world: &mut atlas_ecs::World) {
        let (asked, texts) = (self.asked.into_inner(), self.texts.into_inner());
        if !texts.is_empty() {
            give_texts(self.names, texts, world);
        }
        if asked.is_empty() {
            return;
        }
        let entities: Vec<_> = world.iter_entities().collect();
        for (name, visible) in asked {
            let Some(path) = self.names.paths.get(&name) else {
                continue;
            };
            for &entity in &entities {
                if let Some(screen) = world.get_mut::<UiScreen>(entity) {
                    if &screen.document == path {
                        screen.visible = visible;
                    }
                }
            }
        }
    }
}

impl UiScreens for ScreenRequests<'_> {
    fn has(&self, name: &str) -> bool {
        self.names.paths.contains_key(name)
    }

    fn set(&self, name: &str, visible: bool) {
        self.asked.borrow_mut().push((name.to_owned(), visible));
        if let Some(path) = self.names.paths.get(name) {
            if let Some(shown) = self.shown.borrow_mut().get_mut(path) {
                *shown = visible;
            }
        }
    }

    fn shown(&self, name: &str) -> bool {
        self.names
            .paths
            .get(name)
            .and_then(|path| self.shown.borrow().get(path).copied())
            .unwrap_or(false)
    }

    fn has_text(&self, label: &str) -> bool {
        self.names.texts.contains_key(label)
    }

    fn set_text(&self, label: &str, text: &str) {
        let mut texts = self.texts.borrow_mut();
        texts.push((label.to_owned(), text.to_owned()));
    }
}

/// Keeps the `texts` of the labels and buttons of `names` on the entities that show their
/// screens.
fn give_texts(names: &ScreenNames, texts: Vec<(String, String)>, world: &mut World) {
    let shows: Vec<(Entity, String)> = world
        .iter_entities()
        .filter_map(|e| Some((e, world.get::<UiScreen>(e)?.document.clone())))
        .collect();
    for (label, text) in texts {
        for (screen, element) in names.texts.get(&label).into_iter().flatten() {
            for (entity, _) in shows.iter().filter(|(_, document)| document == screen) {
                give_text(world, *entity, element, &text);
            }
        }
    }
}

/// Keeps `text` for the `element` of the screen of `entity`. The world is written only when it
/// changes, so a screen that shows the same costs no hash and no rebuild.
fn give_text(world: &mut World, entity: Entity, element: &str, text: &str) {
    let given = world.get::<ScreenTexts>(entity);
    let at = given.and_then(|given| given.texts.iter().position(|t| t.element == element));
    if let (Some(given), Some(at)) = (given, at) {
        if given.texts[at].text == text {
            return;
        }
    }
    if given.is_none() {
        world.insert(entity, ScreenTexts::default());
    }
    let Some(given) = world.get_mut::<ScreenTexts>(entity) else {
        return;
    };
    match at {
        Some(at) => text.clone_into(&mut given.texts[at].text),
        None => given.texts.push(ScreenText {
            element: element.to_owned(),
            text: text.to_owned(),
        }),
    }
}

impl ProjectRun {
    /// The game interface as a frame draws it now: its screens, which are shown and the bound
    /// values (read once per tick). `None` when the scene has no `UiScreen`.
    #[must_use]
    pub fn ui_state(&self) -> Option<UiState> {
        self.ui.as_ref().map(|ui| ui.model.state())
    }

    /// A view that draws this run's interface: the project's font (the bundled default font
    /// without one) and the pictures read at load. `None` when the scene has no `UiScreen`.
    ///
    /// # Errors
    /// The font file does not load as a font.
    pub fn ui_view(&self) -> Option<Result<GameUiView>> {
        self.ui_parts().map(UiParts::view)
    }

    /// What the view of the interface is made of, for the thread that draws it.
    pub(crate) fn ui_parts(&self) -> Option<UiParts> {
        self.ui.as_ref().map(|ui| UiParts {
            font: ui.font.clone(),
            images: ui.images.clone(),
        })
    }

    /// The interface moves of the ticks since the last call, in order, for the view
    /// (`atlas_ui_runtime::GameUiView::navigate`); empty without an interface.
    pub fn ui_take_nav(&mut self) -> Vec<UiNav> {
        self.ui
            .as_mut()
            .map(|ui| std::mem::take(&mut ui.nav))
            .unwrap_or_default()
    }

    /// The interface moves not taken yet ([`ProjectRun::ui_take_nav`]), in order, left in
    /// place: a headless run keeps them all, and its pictures apply the ones they have not seen.
    #[cfg(feature = "capture")]
    pub(crate) fn ui_nav(&self) -> &[UiNav] {
        self.ui.as_ref().map_or(&[], |ui| ui.nav.as_slice())
    }

    /// Gives the next tick the commands of the buttons clicked in a frame
    /// (`atlas_ui_runtime::UiFrame::clicks`); a run without an interface ignores them.
    pub fn ui_press(&mut self, commands: &[String]) {
        if let Some(ui) = self.ui.as_mut() {
            ui.pending.extend_from_slice(commands);
        }
    }
}
