//! Layered parameter resolution with a known origin.

use std::collections::BTreeMap;
use std::sync::Arc;

use atlas_core::{err, Result};
use atlas_math::Fnv1a64;

use crate::errors::{
    BAD_DEFAULT, DUPLICATE_KEY, INVALID_TAG, LAYER_FORBIDDEN, NOT_A_CHOICE, NOT_FOR_USERS,
    OUT_OF_RANGE, READ_ONLY, TYPE_MISMATCH, UNKNOWN_KEY, UNREADABLE,
};
use crate::spec::{Apply, Scope, Spec, Status};
use crate::value::Value;

/// Layer a value comes from; lower ones lose against higher ones. Below all of them is the
/// value declared in code.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Layer {
    /// Values offered by a package.
    Package,
    /// Project file (versioned).
    Project,
    /// Platform values (mobile, desktop, server).
    Platform,
    /// Quality preset.
    Quality,
    /// Local user file.
    User,
    /// Environment variables.
    Environment,
    /// Command line.
    Command,
    /// Runtime override (console, Studio, tests).
    Override,
}

impl Layer {
    /// Whether an end user (or a script of theirs) can write to the layer.
    fn is_user_controlled(self) -> bool {
        matches!(
            self,
            Self::User | Self::Environment | Self::Command | Self::Override
        )
    }

    fn name(self) -> &'static str {
        match self {
            Self::Package => "package",
            Self::Project => "project",
            Self::Platform => "platform",
            Self::Quality => "quality",
            Self::User => "user",
            Self::Environment => "environment",
            Self::Command => "command",
            Self::Override => "override",
        }
    }
}

/// A deprecated parameter that is still set by some layer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeprecatedUse {
    /// The key.
    pub key: String,
    /// The layer that decides its value.
    pub layer: Layer,
    /// The key that replaces it, if any.
    pub replaced_by: Option<&'static str>,
    /// What to tell the user.
    pub note: &'static str,
}

/// Boundary at which changes requested with [`Config::request`] are applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Boundary {
    /// Between two simulation ticks.
    Tick,
    /// Between two frames.
    Frame,
}

/// What one layer says about one parameter: a plain value and values for specific tags.
#[derive(Debug, Default)]
struct Entries {
    plain: Option<Value>,
    /// Sorted, repeat-free tags with the value for when all of them are active.
    tagged: Vec<(Vec<String>, Value)>,
}

impl Entries {
    /// The entry that applies given the active tags: among the plain value and the tagged
    /// entries whose tags are all active, the one with the most tags; for equal counts, the one
    /// whose tags come earliest in the active list (compared tag by tag, best first).
    fn matching(&self, active: &[String]) -> Option<&Value> {
        let mut best: Option<(usize, Vec<usize>, &Value)> =
            self.plain.as_ref().map(|value| (0, Vec::new(), value));
        for (tags, value) in &self.tagged {
            let mut priority: Vec<usize> = tags
                .iter()
                .filter_map(|tag| active.iter().position(|a| a == tag))
                .collect();
            if priority.len() != tags.len() {
                continue;
            }
            priority.sort_unstable();
            let better = best.as_ref().is_none_or(|(count, current, _)| {
                tags.len() > *count || (tags.len() == *count && priority < *current)
            });
            if better {
                best = Some((tags.len(), priority, value));
            }
        }
        best.map(|(_, _, value)| value)
    }
}

/// Identifies a watcher added with [`Config::watch`], to remove it with [`Config::unwatch`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WatchId(u64);

type Handler = Box<dyn FnMut(&Value, &Value) + Send>;

/// The watchers, in the order they were added.
#[derive(Default)]
struct Watchers {
    next: u64,
    list: Vec<(WatchId, String, Handler)>,
}

impl std::fmt::Debug for Watchers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} watchers", self.list.len())
    }
}

/// Set of declared parameters and their layers.
#[derive(Debug)]
pub struct Config {
    pub(crate) specs: BTreeMap<String, Spec>,
    layers: BTreeMap<String, BTreeMap<Layer, Entries>>,
    active: Vec<String>,
    pub(crate) effective: Arc<BTreeMap<String, Value>>,
    pending: Vec<(Layer, String, Value)>,
    restart: Vec<String>,
    changed: Vec<String>,
    watchers: Watchers,
    protected: bool,
}

impl Config {
    /// Creates the configuration with all declared parameters.
    ///
    /// # Errors
    /// `ATL-CFG-0005` if a key is repeated and `ATL-CFG-0008` if a default value does not meet
    /// its own range or options.
    pub fn new(specs: Vec<Spec>) -> Result<Self> {
        let mut map = BTreeMap::new();
        let mut effective = BTreeMap::new();
        for spec in specs {
            let key = spec.key.clone();
            let default = match validate(&spec, spec.default.clone()) {
                Ok(v) => v,
                Err(e) => return Err(err!(BAD_DEFAULT, key = key, reason = e)),
            };
            effective.insert(key.clone(), default);
            if map.insert(key.clone(), spec).is_some() {
                return Err(err!(DUPLICATE_KEY, key = key));
            }
        }
        Ok(Self {
            specs: map,
            layers: BTreeMap::new(),
            active: Vec::new(),
            effective: Arc::new(effective),
            pending: Vec::new(),
            restart: Vec::new(),
            changed: Vec::new(),
            watchers: Watchers::default(),
            protected: false,
        })
    }

    /// Sets a value in a layer.
    ///
    /// # Errors
    /// Unknown key, invalid type, range or option, or a layer not allowed for a security
    /// parameter; in any case nothing changes.
    pub fn set(&mut self, layer: Layer, key: &str, value: Value) -> Result<()> {
        let value = self.check(layer, key, value)?;
        self.store(layer, key, value);
        Ok(())
    }

    /// Sets a value in a layer that applies only while every tag in `tags` is active (see
    /// [`Config::set_active_tags`]): `&["mobile"]`, `&["mobile", "low_end"]`. Inside one layer the
    /// entry with the most matching tags wins over the plain value and over fewer tags; a higher
    /// layer still beats a lower one whatever their tags. The order of `tags` does not matter,
    /// and an empty list is a plain [`Config::set`].
    ///
    /// # Errors
    /// `ATL-CFG-0010` for a tag that is not valid, and the errors of [`Config::set`]; in any
    /// case nothing changes.
    pub fn set_tagged(
        &mut self,
        layer: Layer,
        tags: &[&str],
        key: &str,
        value: Value,
    ) -> Result<()> {
        let tags = canonical_tags(tags)?;
        let value = self.check(layer, key, value)?;
        if tags.is_empty() {
            self.store(layer, key, value);
            return Ok(());
        }
        let entries = self
            .layers
            .entry(key.to_owned())
            .or_default()
            .entry(layer)
            .or_default();
        match entries.tagged.iter_mut().find(|(t, _)| *t == tags) {
            Some((_, slot)) => *slot = value,
            None => entries.tagged.push((tags, value)),
        }
        self.recompute(key);
        Ok(())
    }

    /// Removes the entry of a layer for exactly these tags (a missing one is ignored).
    pub fn unset_tagged(&mut self, layer: Layer, tags: &[&str], key: &str) {
        let Ok(tags) = canonical_tags(tags) else {
            return;
        };
        if tags.is_empty() {
            if let Some(entries) = self.layers.get_mut(key).and_then(|l| l.get_mut(&layer)) {
                entries.plain = None;
            }
        } else if let Some(entries) = self.layers.get_mut(key).and_then(|l| l.get_mut(&layer)) {
            entries.tagged.retain(|(t, _)| *t != tags);
        }
        self.recompute(key);
    }

    /// Sets the active tags (`["mobile", "low_end"]`), most important first: when two entries
    /// of a layer match with the same number of tags, the one whose tags come first in this list
    /// wins. Every effective value is recomputed; the ones that changed are reported by
    /// [`Config::take_changed`] and to the watchers.
    ///
    /// # Errors
    /// `ATL-CFG-0010` for a tag that is not valid; nothing changes.
    pub fn set_active_tags(&mut self, tags: &[&str]) -> Result<()> {
        let mut active: Vec<String> = Vec::with_capacity(tags.len());
        for tag in tags {
            check_tag(tag)?;
            if !active.iter().any(|a| a == tag) {
                active.push((*tag).to_owned());
            }
        }
        self.active = active;
        let keys: Vec<String> = self.specs.keys().cloned().collect();
        for key in keys {
            self.recompute(&key);
        }
        Ok(())
    }

    /// Returns the active tags, most important first.
    #[must_use]
    pub fn active_tags(&self) -> &[String] {
        &self.active
    }

    /// Calls `handler(old, new)` whenever the effective value of `key` changes, from any cause
    /// (a set, an unset, a commit at a boundary, a batch, a change of the active tags), once
    /// per change and in the order the handlers were added. A value set to what it already was,
    /// or changed in a layer that a higher one hides, is not a change. Handlers run while the
    /// change is being made and cannot call back into the `Config`.
    ///
    /// # Errors
    /// `ATL-CFG-0001` for an unknown key.
    pub fn watch(
        &mut self,
        key: &str,
        handler: impl FnMut(&Value, &Value) + Send + 'static,
    ) -> Result<WatchId> {
        if !self.specs.contains_key(key) {
            return Err(err!(UNKNOWN_KEY, key = key));
        }
        let id = WatchId(self.watchers.next);
        self.watchers.next += 1;
        self.watchers
            .list
            .push((id, key.to_owned(), Box::new(handler)));
        Ok(id)
    }

    /// Removes a watcher; returns whether it existed.
    pub fn unwatch(&mut self, id: WatchId) -> bool {
        let before = self.watchers.list.len();
        self.watchers.list.retain(|(w, _, _)| *w != id);
        self.watchers.list.len() != before
    }

    /// The keys that have a value (plain or tagged) in `layer`.
    pub(crate) fn keys_in(&self, layer: Layer) -> Vec<String> {
        self.layers
            .iter()
            .filter(|(_, per_key)| per_key.contains_key(&layer))
            .map(|(key, _)| key.clone())
            .collect()
    }

    /// The plain values a layer holds, by key. Entries for specific tags are not included.
    #[must_use]
    pub fn layer_values(&self, layer: Layer) -> BTreeMap<String, Value> {
        self.layers
            .iter()
            .filter_map(|(key, per_key)| {
                let value = per_key.get(&layer)?.plain.as_ref()?;
                Some((key.clone(), value.clone()))
            })
            .collect()
    }

    /// What a layer holds that is worth saving: its plain values that differ from the declared
    /// default. A value equal to what a lower layer says is kept, because the file is the
    /// user's own statement and the lower layer may change.
    #[must_use]
    pub fn layer_changes(&self, layer: Layer) -> BTreeMap<String, Value> {
        let mut values = self.layer_values(layer);
        values.retain(|key, value| {
            self.specs
                .get(key)
                .is_some_and(|spec| spec.default != *value)
        });
        values
    }

    /// The plain value a layer holds for a key (tagged entries are not looked at).
    pub(crate) fn stored_in(&self, layer: Layer, key: &str) -> Option<&Value> {
        self.layers.get(key)?.get(&layer)?.plain.as_ref()
    }

    /// Removes the value of a layer, plain and tagged (the next one takes over again).
    pub fn unset(&mut self, layer: Layer, key: &str) {
        if let Some(per_key) = self.layers.get_mut(key) {
            per_key.remove(&layer);
        }
        self.recompute(key);
    }

    /// Turns the protected mode on or off. In a protected build the layers an end user controls
    /// (user file, environment, command line, runtime override) cannot set a key that is not
    /// [`Spec::user_editable`] or that is a [`Spec::cheat`]; the error names the key. Values
    /// already stored are not removed.
    pub fn set_protected(&mut self, protected: bool) {
        self.protected = protected;
    }

    /// The deprecated parameters that some layer sets, with the layer that decides each and
    /// what replaces it, ordered by key.
    #[must_use]
    pub fn deprecated_in_use(&self) -> Vec<DeprecatedUse> {
        let mut used = Vec::new();
        for (key, spec) in &self.specs {
            let Status::Deprecated { replaced_by, note } = spec.status else {
                continue;
            };
            if let Some(Some(layer)) = self.provenance(key) {
                used.push(DeprecatedUse {
                    key: key.clone(),
                    layer,
                    replaced_by,
                    note,
                });
            }
        }
        used
    }

    /// Returns the effective value.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.effective.get(key)
    }

    /// Returns the effective value as a `bool`.
    #[must_use]
    pub fn get_bool(&self, key: &str) -> Option<bool> {
        match self.get(key)? {
            Value::Bool(v) => Some(*v),
            _ => None,
        }
    }

    /// Returns the effective value as an integer.
    #[must_use]
    pub fn get_int(&self, key: &str) -> Option<i64> {
        match self.get(key)? {
            Value::Int(v) => Some(*v),
            _ => None,
        }
    }

    /// Returns the effective value as a real (integers are read as reals).
    #[must_use]
    #[expect(clippy::cast_precision_loss, reason = "parameter integers are small")]
    pub fn get_float(&self, key: &str) -> Option<f64> {
        match self.get(key)? {
            Value::Float(v) => Some(*v),
            Value::Int(v) => Some(*v as f64),
            _ => None,
        }
    }

    /// Returns the effective value as text.
    #[must_use]
    pub fn get_text(&self, key: &str) -> Option<&str> {
        match self.get(key)? {
            Value::Text(v) => Some(v),
            _ => None,
        }
    }

    /// Returns the layer that decides the value: `Some(None)` if it is the one declared in code,
    /// `None` if the key does not exist.
    #[must_use]
    pub fn provenance(&self, key: &str) -> Option<Option<Layer>> {
        self.specs.get(key)?;
        Some(self.layers.get(key).and_then(|per_key| {
            per_key
                .iter()
                .rev()
                .find(|(_, entries)| entries.matching(&self.active).is_some())
                .map(|(layer, _)| *layer)
        }))
    }

    /// Returns the full chain of values, from the highest layer to the declared value.
    #[must_use]
    pub fn explain(&self, key: &str) -> Option<Vec<(Option<Layer>, Value)>> {
        let spec = self.specs.get(key)?;
        let mut chain: Vec<(Option<Layer>, Value)> = self
            .layers
            .get(key)
            .into_iter()
            .flat_map(|per_key| per_key.iter().rev())
            .filter_map(|(layer, entries)| {
                entries
                    .matching(&self.active)
                    .map(|value| (Some(*layer), value.clone()))
            })
            .collect();
        chain.push((None, spec.default.clone()));
        Some(chain)
    }

    /// Returns the declaration of a parameter.
    #[must_use]
    pub fn spec(&self, key: &str) -> Option<&Spec> {
        self.specs.get(key)
    }

    /// Returns all declarations, ordered by key.
    pub fn specs(&self) -> impl Iterator<Item = &Spec> {
        self.specs.values()
    }

    /// Applies a map of `key: value` entries (read from a parameter file by `atlas-format`) to a
    /// layer, entirely or not at all.
    ///
    /// # Errors
    /// The error of the first invalid entry: an unknown key, a value of the wrong type or outside
    /// its range or choices, or a layer that is forbidden for the key.
    pub fn load_entries(&mut self, layer: Layer, entries: BTreeMap<String, Value>) -> Result<()> {
        self.apply_batch(layer, entries)
    }

    /// Reads environment variables: those starting with `prefix` are mapped to a parameter (the
    /// key in uppercase with `_` instead of `.`); the others are ignored. It is applied entirely
    /// or not at all.
    ///
    /// # Errors
    /// A variable with the prefix that matches no parameter, or an unreadable value.
    pub fn load_env<I>(&mut self, layer: Layer, prefix: &str, vars: I) -> Result<()>
    where
        I: IntoIterator<Item = (String, String)>,
    {
        let mut entries = BTreeMap::new();
        for (name, text) in vars {
            let Some(rest) = name.strip_prefix(prefix) else {
                continue;
            };
            let Some(spec) = self
                .specs
                .values()
                .find(|s| s.key.to_uppercase().replace(['.', '-'], "_") == rest)
            else {
                return Err(err!(UNKNOWN_KEY, key = name));
            };
            entries.insert(spec.key.clone(), parse_text(spec, &text)?);
        }
        self.apply_batch(layer, entries)
    }

    /// Reads `key=value` assignments (command line); the value is read according to the declared
    /// type.
    ///
    /// # Errors
    /// Missing `=`, unknown key or unreadable value.
    pub fn load_assignments<I>(&mut self, layer: Layer, assignments: I) -> Result<()>
    where
        I: IntoIterator<Item = String>,
    {
        let mut entries = BTreeMap::new();
        for assignment in assignments {
            let Some((key, text)) = assignment.split_once('=') else {
                return Err(err!(
                    UNREADABLE,
                    text = assignment,
                    key = "",
                    expected = "key=value"
                ));
            };
            let Some(spec) = self.specs.get(key) else {
                return Err(err!(UNKNOWN_KEY, key = key));
            };
            entries.insert(key.to_owned(), parse_text(spec, text)?);
        }
        self.apply_batch(layer, entries)
    }

    /// Requests a runtime change: it is validated immediately and applied at the boundary the
    /// parameter specifies (`Live` immediately; `Restart` and `Build` are noted and not hot
    /// applied).
    ///
    /// # Errors
    /// The same as [`Config::set`].
    pub fn request(&mut self, layer: Layer, key: &str, value: Value) -> Result<()> {
        let value = self.check(layer, key, value)?;
        let apply = self.specs.get(key).map_or(Apply::Live, |s| s.apply);
        match apply {
            Apply::Live => self.store(layer, key, value),
            Apply::NextTick | Apply::NextFrame => {
                self.pending.push((layer, key.to_owned(), value));
            }
            Apply::Restart | Apply::Build => {
                if !self.restart.iter().any(|k| k == key) {
                    self.restart.push(key.to_owned());
                }
            }
        }
        Ok(())
    }

    /// Applies the requested changes that were waiting for this boundary.
    pub fn commit(&mut self, boundary: Boundary) {
        let wanted = match boundary {
            Boundary::Tick => Apply::NextTick,
            Boundary::Frame => Apply::NextFrame,
        };
        let pending = std::mem::take(&mut self.pending);
        for (layer, key, value) in pending {
            if self.specs.get(&key).map(|s| s.apply) == Some(wanted) {
                self.store(layer, &key, value);
            } else {
                self.pending.push((layer, key, value));
            }
        }
    }

    /// Returns the keys whose requested change needs a restart (or a rebuild).
    #[must_use]
    pub fn restart_required(&self) -> Vec<&str> {
        self.restart.iter().map(String::as_str).collect()
    }

    /// Returns the keys whose effective value changed since the last call, without repeats.
    pub fn take_changed(&mut self) -> Vec<String> {
        std::mem::take(&mut self.changed)
    }

    /// Returns an immutable view of the effective values: it does not see later changes and is
    /// read without locks.
    #[must_use]
    pub fn snapshot(&self) -> Arc<BTreeMap<String, Value>> {
        Arc::clone(&self.effective)
    }

    /// Returns the hash of the `Simulation`-scope parameters (effective values, in key order):
    /// replays store it and network peers compare it.
    #[must_use]
    pub fn config_hash(&self) -> u64 {
        let mut hasher = Fnv1a64::new();
        for (key, spec) in &self.specs {
            if spec.scope != Scope::Simulation {
                continue;
            }
            let Some(value) = self.effective.get(key) else {
                continue;
            };
            hasher.write(key.as_bytes());
            hasher.write(&[0]);
            match value {
                Value::Bool(v) => hasher.write(&[1, u8::from(*v)]),
                Value::Int(v) => {
                    hasher.write(&[2]);
                    hasher.write(&v.to_le_bytes());
                }
                Value::Float(v) => {
                    hasher.write(&[3]);
                    hasher.write(&v.to_bits().to_le_bytes());
                }
                Value::Text(v) => {
                    hasher.write(&[4]);
                    hasher.write(v.as_bytes());
                    hasher.write(&[0]);
                }
            }
        }
        hasher.finish()
    }

    /// What [`Config::set`] would store for `value`, without storing it.
    ///
    /// # Errors
    /// The errors of [`Config::set`].
    pub fn check(&self, layer: Layer, key: &str, value: Value) -> Result<Value> {
        let Some(spec) = self.specs.get(key) else {
            return Err(err!(UNKNOWN_KEY, key = key));
        };
        if spec.scope == Scope::Security && layer == Layer::Package {
            return Err(err!(LAYER_FORBIDDEN, layer = layer.name(), key = key));
        }
        if spec.read_only {
            return Err(err!(READ_ONLY, key = key));
        }
        if self.protected && layer.is_user_controlled() && (spec.cheat || !spec.is_user_editable())
        {
            return Err(err!(NOT_FOR_USERS, layer = layer.name(), key = key));
        }
        validate(spec, value)
    }

    fn apply_batch(&mut self, layer: Layer, entries: BTreeMap<String, Value>) -> Result<()> {
        let mut checked = Vec::with_capacity(entries.len());
        for (key, value) in entries {
            let value = self.check(layer, &key, value)?;
            checked.push((key, value));
        }
        for (key, value) in checked {
            self.store(layer, &key, value);
        }
        Ok(())
    }

    pub(crate) fn store(&mut self, layer: Layer, key: &str, value: Value) {
        self.layers
            .entry(key.to_owned())
            .or_default()
            .entry(layer)
            .or_default()
            .plain = Some(value);
        self.recompute(key);
    }

    fn recompute(&mut self, key: &str) {
        let Some(spec) = self.specs.get(key) else {
            return;
        };
        let value = self
            .layers
            .get(key)
            .and_then(|per_key| {
                per_key
                    .values()
                    .rev()
                    .find_map(|entries| entries.matching(&self.active))
            })
            .unwrap_or(&spec.default)
            .clone();
        let old = self.effective.get(key).cloned();
        if old.as_ref() != Some(&value) {
            Arc::make_mut(&mut self.effective).insert(key.to_owned(), value.clone());
            if !self.changed.iter().any(|k| k == key) {
                self.changed.push(key.to_owned());
            }
            if let Some(old) = old {
                for (_, watched, handler) in &mut self.watchers.list {
                    if watched == key {
                        handler(&old, &value);
                    }
                }
            }
        }
    }
}

/// A tag is 1 to 64 characters of lowercase letters, digits, `_` and `-`.
fn check_tag(tag: &str) -> Result<()> {
    let valid = !tag.is_empty()
        && tag.len() <= 64
        && tag
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-');
    if valid {
        Ok(())
    } else {
        Err(err!(INVALID_TAG, tag = tag))
    }
}

/// Sorted, repeat-free tags, each checked.
fn canonical_tags(tags: &[&str]) -> Result<Vec<String>> {
    let mut list = Vec::with_capacity(tags.len());
    for tag in tags {
        check_tag(tag)?;
        list.push((*tag).to_owned());
    }
    list.sort();
    list.dedup();
    Ok(list)
}

/// Checks type, range and options; an integer is accepted for a real parameter.
#[expect(clippy::cast_precision_loss, reason = "parameter integers are small")]
fn validate(spec: &Spec, value: Value) -> Result<Value> {
    let key = spec.key.as_str();
    let value = match (&spec.default, value) {
        (Value::Bool(_), v @ Value::Bool(_))
        | (Value::Int(_), v @ Value::Int(_))
        | (Value::Float(_), v @ Value::Float(_))
        | (Value::Text(_), v @ Value::Text(_)) => v,
        (Value::Float(_), Value::Int(i)) => Value::Float(i as f64),
        (expected, got) => {
            return Err(err!(
                TYPE_MISMATCH,
                key = key,
                expected = expected.type_name(),
                got = got.type_name()
            ));
        }
    };
    if let Some((min, max)) = spec.range {
        let number = match &value {
            Value::Int(i) => Some(*i as f64),
            Value::Float(f) => Some(*f),
            _ => None,
        };
        if let Some(n) = number {
            if n.is_nan() || n < min || n > max {
                return Err(err!(
                    OUT_OF_RANGE,
                    key = key,
                    value = value,
                    min = min,
                    max = max
                ));
            }
        }
    }
    if let Value::Text(text) = &value {
        if !spec.choices.is_empty() && !spec.choices.iter().any(|c| c == text) {
            return Err(err!(
                NOT_A_CHOICE,
                key = key,
                value = text,
                choices = spec.choices.join(", ")
            ));
        }
    }
    Ok(value)
}

/// Parses a text (environment, command line) according to the declared type of the parameter.
fn parse_text(spec: &Spec, text: &str) -> Result<Value> {
    let parsed = match &spec.default {
        Value::Bool(_) => match text {
            "true" | "1" => Some(Value::Bool(true)),
            "false" | "0" => Some(Value::Bool(false)),
            _ => None,
        },
        Value::Int(_) => text.parse().ok().map(Value::Int),
        Value::Float(_) => text.parse().ok().map(Value::Float),
        Value::Text(_) => Some(Value::Text(text.to_owned())),
    };
    parsed.ok_or_else(|| {
        let expected = match &spec.default {
            Value::Bool(_) => "true or false",
            Value::Int(_) => "an integer",
            Value::Float(_) => "a number",
            Value::Text(_) => "text",
        };
        err!(UNREADABLE, key = spec.key, text = text, expected = expected)
    })
}
