//! What the declarations of the game interface read, in cells ([`Watched`]): the documents, which
//! screens are shown, the values of each screen and the theme. A declaration is given this and
//! nothing else of the state, so a screen cannot show something its root did not see it read.

use std::sync::Arc;

use atlas_ui_host::{Input, Model, Watched};
use atlas_ui_style::Theme;

use crate::document::UiDocument;
use crate::list::ListRows;
use crate::model::{BoundValue, Loaded, ScreenLive, UiState};

/// The values of a screen, told by identity: a change stores others ([`UiState`] shares them).
#[derive(Clone, Debug)]
struct Values(Arc<ScreenLive>);

impl PartialEq for Values {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// The cells of one state.
#[derive(Debug)]
pub(crate) struct Cells {
    loaded: Watched<Loaded>,
    shown: Watched<Vec<bool>>,
    pub(crate) theme: Watched<Theme>,
    /// By screen.
    values: Vec<Watched<Values>>,
}

impl Model for Cells {
    fn inputs(&self, each: &mut dyn FnMut(&dyn Input)) {
        let Self {
            loaded,
            shown,
            theme,
            values,
        } = self;
        each(loaded);
        each(shown);
        each(theme);
        for screen in values {
            each(screen);
        }
    }
}

impl Cells {
    pub(crate) fn new(theme: Theme) -> Self {
        Self {
            loaded: Watched::default(),
            shown: Watched::default(),
            theme: Watched::new(theme),
            values: Vec::new(),
        }
    }

    /// Takes `state`: what differs from the one before is a change. Whether its documents are
    /// others (a load or a reload).
    pub(crate) fn take(&mut self, state: &UiState) -> bool {
        let others = *self.loaded != state.loaded;
        if others {
            self.loaded.assign(state.loaded.clone());
            self.values.clear();
        }
        if *self.shown != state.live.visible {
            self.shown.assign(state.live.visible.clone());
        }
        for (i, live) in state.live.screens.iter().enumerate() {
            let values = Values(live.clone());
            match self.values.get_mut(i) {
                Some(cell) => cell.assign(values),
                None => self.values.push(Watched::new(values)),
            }
        }
        others
    }

    /// How many screens there are.
    pub(crate) fn count(&self) -> usize {
        self.loaded.screens.len()
    }

    /// Whether the screen at `screen` is shown.
    pub(crate) fn shown(&self, screen: usize) -> bool {
        self.shown.get(screen).copied().unwrap_or(false)
    }

    /// The document of the screen at `screen`.
    pub(crate) fn document(&self, screen: usize) -> Option<&UiDocument> {
        Some(&self.loaded.screens.get(screen)?.document)
    }

    /// What the element at the joined key path `path` of the screen at `screen` shows.
    pub(crate) fn value_at(&self, screen: usize, path: &str) -> Option<&BoundValue> {
        let values = &self.values.get(screen)?.0;
        self.loaded.index.get(screen)?.value(values, path)
    }

    /// The rows of the list at the joined key path `path` of the screen at `screen`.
    pub(crate) fn list_at(&self, screen: usize, path: &str) -> Option<ListRows<'_>> {
        let values = &self.values.get(screen)?.0;
        self.loaded.index.get(screen)?.list(values, path)
    }
}
