//! The selection of the open scene: entity ids, the primary one (what the inspector shows) and
//! the anchor of a range. A click replaces it, `Ctrl` toggles one id, `Shift` selects the rows
//! from the anchor to the clicked one in the order the hierarchy shows them.

/// How a click changes the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    /// Select this id only.
    Replace,
    /// Add or remove this id (`Ctrl`).
    Toggle,
    /// Select the rows from the anchor to this id (`Shift`).
    Range,
}

/// Selected entity ids.
#[derive(Clone, Debug, Default)]
pub struct Selection {
    ids: Vec<String>,
    primary: Option<String>,
    anchor: Option<String>,
    picks: u64,
}

/// Two selections of the same ids are the same, however they came.
impl PartialEq for Selection {
    fn eq(&self, other: &Self) -> bool {
        (&self.ids, &self.primary, &self.anchor) == (&other.ids, &other.primary, &other.anchor)
    }
}

impl Eq for Selection {}

impl Selection {
    /// The selected ids, in the order they were selected (a range in row order).
    #[must_use]
    pub fn ids(&self) -> &[String] {
        &self.ids
    }

    /// The id the inspector shows: the last one clicked that is still selected.
    #[must_use]
    pub fn primary(&self) -> Option<&str> {
        self.primary.as_deref()
    }

    /// Whether `id` is selected.
    #[must_use]
    pub fn contains(&self, id: &str) -> bool {
        self.ids.iter().any(|s| s == id)
    }

    /// Moves on every pick, also of what is selected already (the inspector then shows it).
    #[must_use]
    pub fn picks(&self) -> u64 {
        self.picks
    }

    /// Selects nothing.
    pub fn clear(&mut self) {
        *self = Self {
            picks: self.picks,
            ..Self::default()
        };
    }

    /// Selects exactly `id`.
    pub fn set(&mut self, id: &str) {
        self.picks += 1;
        self.ids = vec![id.to_owned()];
        self.primary = Some(id.to_owned());
        self.anchor = Some(id.to_owned());
    }

    /// Adds `id` (it becomes the primary one and the anchor); an id already selected stays
    /// where it is.
    pub fn add(&mut self, id: &str) {
        self.picks += 1;
        if !self.contains(id) {
            self.ids.push(id.to_owned());
        }
        self.primary = Some(id.to_owned());
        self.anchor = Some(id.to_owned());
    }

    /// Removes `id` if it is selected; the primary becomes the last one left.
    pub fn remove(&mut self, id: &str) {
        let before = self.ids.len();
        self.ids.retain(|s| s != id);
        if self.ids.len() != before && self.primary.as_deref() == Some(id) {
            self.primary = self.ids.last().cloned();
        }
        if self.anchor.as_deref() == Some(id) {
            self.anchor.clone_from(&self.primary);
        }
    }

    /// Applies a click on `id`; `order` is the row order of the hierarchy (visible rows).
    pub fn click(&mut self, id: &str, pick: Pick, order: &[&str]) {
        self.picks += 1;
        match pick {
            Pick::Replace => self.set(id),
            Pick::Toggle => {
                if let Some(i) = self.ids.iter().position(|s| s == id) {
                    self.ids.remove(i);
                    self.primary = self.ids.last().cloned();
                } else {
                    self.ids.push(id.to_owned());
                    self.primary = Some(id.to_owned());
                }
                self.anchor = Some(id.to_owned());
            }
            Pick::Range => {
                let from = self
                    .anchor
                    .as_deref()
                    .and_then(|a| order.iter().position(|s| *s == a));
                let to = order.iter().position(|s| *s == id);
                let (Some(from), Some(to)) = (from, to) else {
                    self.set(id);
                    return;
                };
                let (lo, hi) = if from <= to { (from, to) } else { (to, from) };
                self.ids = order[lo..=hi].iter().map(|s| (*s).to_owned()).collect();
                self.primary = Some(id.to_owned());
            }
        }
    }

    /// Drops the ids `exists` refuses (deleted entities); the primary and anchor follow.
    /// Returns whether anything changed.
    pub fn retain(&mut self, exists: impl Fn(&str) -> bool) -> bool {
        let before = self.ids.len();
        self.ids.retain(|s| exists(s));
        if self.primary.as_deref().is_some_and(|p| !exists(p)) {
            self.primary = self.ids.last().cloned();
        }
        if self.anchor.as_deref().is_some_and(|a| !exists(a)) {
            self.anchor.clone_from(&self.primary);
        }
        self.ids.len() != before
    }
}
