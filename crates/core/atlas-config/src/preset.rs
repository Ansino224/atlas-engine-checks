//! Systems that bring their own parameters, and named presets that set several at once.
//!
//! A **system** (collision, rendering, audio) declares its parameters as a [`Configurable`]: a
//! key prefix, the list of [`Spec`]s and a typed struct read from the effective values. A
//! **preset** is a named bundle of values (the quality levels of Unity, the collision profiles of
//! Unreal) applied to the `Quality` layer, so it sits above what the project file says and below
//! what the user, the environment, the command line and a runtime override say.

use std::sync::Arc;

use atlas_core::{err, Result};

use crate::config::{Config, Layer};
use crate::errors::DUPLICATE_KEY;
use crate::spec::Spec;
use crate::value::Value;

/// A system with its own parameters.
///
/// Keys of one system start with its [`PREFIX`](Configurable::PREFIX) and a dot
/// (`collision.pair_reuse`), so two systems never clash and a tool can group them.
pub trait Configurable: Sized {
    /// The first part of every key of the system.
    const PREFIX: &'static str;

    /// The parameters of the system with their defaults, ranges and documentation.
    fn specs() -> Vec<Spec>;

    /// Reads the system's settings from the effective values. Never fails: the configuration
    /// only holds values that passed their own checks, and a key that is not registered gives
    /// the value in `Self::specs()`.
    fn read(config: &Config) -> Self;
}

/// Whether a preset still holds (see [`Config::preset_status`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PresetStatus {
    /// The preset is applied and nothing hides any of its values.
    Applied,
    /// The preset is applied, but these keys are decided by a higher layer with another value
    /// (the interface says "Custom").
    Overridden(Vec<(String, Layer)>),
    /// The `Quality` layer does not hold this preset.
    Absent,
}

/// A named bundle of values for the `Quality` layer.
#[derive(Clone, Debug, PartialEq)]
pub struct Preset {
    name: String,
    values: Vec<(String, Value)>,
}

impl Preset {
    /// An empty preset.
    #[must_use]
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            values: Vec::new(),
        }
    }

    /// Sets a value; a second value for the same key replaces the first.
    #[must_use]
    pub fn with(mut self, key: &str, value: impl Into<Value>) -> Self {
        let value = value.into();
        match self.values.iter_mut().find(|(k, _)| k == key) {
            Some(slot) => slot.1 = value,
            None => self.values.push((key.to_owned(), value)),
        }
        self
    }

    /// The name of the preset.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The values, in the order they were added.
    #[must_use]
    pub fn values(&self) -> &[(String, Value)] {
        &self.values
    }
}

impl Config {
    /// Adds the parameters of a system after the configuration was created. All or nothing.
    ///
    /// # Errors
    /// `ATL-CFG-0005` if a key is already declared (or repeated in `specs`) and `ATL-CFG-0008` if
    /// a default does not meet its own range or options; nothing is added.
    pub fn register(&mut self, specs: Vec<Spec>) -> Result<()> {
        // A key that is already declared; repeats inside `specs` are found by `new` below.
        if let Some(spec) = specs.iter().find(|s| self.specs.contains_key(&s.key)) {
            return Err(err!(DUPLICATE_KEY, key = spec.key.clone()));
        }
        // Build the new parameters on a scratch configuration to reuse the checks of `new`.
        let scratch = Self::new(specs.clone())?;
        for spec in specs {
            let key = spec.key.clone();
            if let Some(value) = scratch.get(&key) {
                Arc::make_mut(&mut self.effective).insert(key.clone(), value.clone());
            }
            self.specs.insert(key, spec);
        }
        Ok(())
    }

    /// Registers the parameters of a system and returns its settings.
    ///
    /// # Errors
    /// The errors of [`Config::register`].
    pub fn register_system<T: Configurable>(&mut self) -> Result<T> {
        self.register(T::specs())?;
        Ok(T::read(self))
    }

    /// Reads the settings of a system from the effective values.
    #[must_use]
    pub fn read<T: Configurable>(&self) -> T {
        T::read(self)
    }

    /// Applies a preset to the `Quality` layer, replacing the previous preset. All or nothing:
    /// if any value is unknown or invalid, nothing changes and the previous preset stays.
    ///
    /// # Errors
    /// The errors of [`Config::set`] for the first value that is refused.
    pub fn apply_preset(&mut self, preset: &Preset) -> Result<()> {
        let mut checked = Vec::with_capacity(preset.values.len());
        for (key, value) in &preset.values {
            checked.push((key.clone(), self.check(Layer::Quality, key, value.clone())?));
        }
        self.clear_preset();
        for (key, value) in checked {
            self.store(Layer::Quality, &key, value);
        }
        Ok(())
    }

    /// Says whether `preset` is the one applied and whether something hides part of it.
    #[must_use]
    pub fn preset_status(&self, preset: &Preset) -> PresetStatus {
        let quality = self.keys_in(Layer::Quality);
        let held = !preset.values.is_empty()
            && quality.len() == preset.values.len()
            && preset
                .values
                .iter()
                .all(|(key, value)| self.stored_in(Layer::Quality, key) == Some(value));
        if !held {
            return PresetStatus::Absent;
        }
        let mut hidden: Vec<(String, Layer)> = Vec::new();
        for (key, value) in &preset.values {
            if self.get(key) != Some(value) {
                if let Some(Some(layer)) = self.provenance(key) {
                    hidden.push((key.clone(), layer));
                }
            }
        }
        hidden.sort();
        if hidden.is_empty() {
            PresetStatus::Applied
        } else {
            PresetStatus::Overridden(hidden)
        }
    }

    /// Removes whatever preset is applied (every value of the `Quality` layer).
    pub fn clear_preset(&mut self) {
        let keys = self.keys_in(Layer::Quality);
        for key in keys {
            self.unset(Layer::Quality, &key);
        }
    }
}
