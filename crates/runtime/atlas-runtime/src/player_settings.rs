//! The settings of the person who plays (runtime robustness RR-2): what they chose for the window
//! and the sound, over what the project starts with
//! ([`player_settings_of`](atlas_project::player_settings_of)).
//!
//! The one copy of a run is the resource [`PlayerSettings`]: a system or a script
//! (`setting_set_number`, `setting_set_text`) changes a setting, the window and the audio follow
//! it at once (`window_settings`, `audio`), and the change ends with the run.
//!
//! A game whose developer asks for it (`player_settings.enabled`, off by default) keeps the
//! choices: in the run of a person who plays it exported, the settings of `player_settings.keep`
//! are in `settings.atl` in the game's own folder of the user, a parameter file
//! (`//! atlas config 1`) with only what differs from the game. Without it nothing here touches
//! the disk. The file:
//!
//! - It is read before the window opens. A file never stops the game: one that cannot be parsed
//!   is renamed `settings.bad.atl` (the last one is kept), a value that is wrong is left out alone,
//!   and each is a line of the log.
//! - It is written [`QUIET`] after a change and when the run ends, atomically. What this version
//!   did not understand of the file it replaces is kept as `settings.bad.atl` first.
//! - A setting the developer did not list is neither taken from it nor written to it.
//! - A value this machine cannot do now (a monitor that is not plugged in) is no wrong value: the
//!   window falls back and the choice stays.
//!
//! Every other run (`atlas run`, the Studio, a run without a window) starts with the project's
//! settings and forgets the changes, so its result never depends on a file of the machine.

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use atlas_config::{Config, Layer, SaveDebounce, Value};
use atlas_format::{config_document, config_text, update_text, Document, Limits};
use atlas_reflect::Value as Written;

/// The file of the settings, in the game's folder of the user.
pub(crate) const SETTINGS_FILE: &str = "settings.atl"; // fixed: runtime robustness section 7
/// The last settings file that could not be read whole, beside it.
pub(crate) const BAD_SETTINGS_FILE: &str = "settings.bad.atl"; // fixed: runtime robustness section 7
/// The type of the document.
const DOCUMENT: &str = "config"; // fixed: the parameter files of atlas-format
/// The version of the file this build writes and reads whole.
const VERSION: u32 = 1; // fixed: the version `config_document` writes; a change is a format upgrade
/// The largest file read; a longer one is not ours.
const MAX_BYTES: u64 = 64 * 1024; // fixed: hundreds of times the file with every setting
/// The longest text of a setting, in bytes.
const MAX_TEXT: usize = 128; // fixed: far past the name of a monitor
/// The most lines said about one file.
const MAX_LINES: usize = 16; // fixed: more than the settings there are, and never a flooded log
/// How long after the last change the file is written.
const QUIET: Duration = Duration::from_secs(1); // fixed: a slider that moves writes once, when it stops
/// The longest a change waits while others follow.
const LONGEST: Duration = Duration::from_secs(10); // fixed: what a power cut can lose
/// How every line of this module starts.
const WARNING: &str = "atlas run: warning: "; // fixed: the word a run's warnings start with

/// The settings of the person who plays: a resource of every run. A clone is the same settings.
#[derive(Clone)]
pub struct PlayerSettings(Arc<Shared>);

struct Shared {
    inner: Mutex<Inner>,
    /// How many changes there were, so a frame knows with one read that there is none.
    changes: AtomicU64,
    /// Whether there is a file, so a run without one asks nothing more.
    keeps: AtomicBool,
    /// The start of the clock of the debounce.
    born: Instant,
}

struct Inner {
    /// The project's values, and the person's over them ([`Layer::User`]).
    config: Config,
    /// The settings the game keeps for the person; none for a game that did not ask.
    kept: Vec<String>,
    /// Where the person's values are kept; `None` keeps them for the run only.
    file: Option<KeptFile>,
    debounce: SaveDebounce,
    /// A change is not in the file yet.
    dirty: bool,
}

/// The settings file of a person.
struct KeptFile {
    path: PathBuf,
    /// What it holds; `None` for no file.
    text: Option<String>,
    /// Part of what it holds was not taken: it is kept aside before it is replaced.
    unread: bool,
}

impl std::fmt::Debug for PlayerSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlayerSettings")
            .field("changes", &self.changes())
            .finish_non_exhaustive()
    }
}

impl PlayerSettings {
    /// The settings of a run whose project has the settings text `text`, read from `file`.
    ///
    /// # Errors
    /// Those of [`atlas_project::player_settings_of`] and
    /// [`atlas_project::kept_player_settings_of`].
    pub(crate) fn of_project(file: &str, text: Option<&str>) -> atlas_core::Result<Self> {
        let config = atlas_project::player_settings_of(file, text)?;
        let kept = atlas_project::kept_player_settings_of(file, text)?;
        Ok(Self(Arc::new(Shared {
            inner: Mutex::new(Inner {
                config,
                kept,
                file: None,
                debounce: SaveDebounce::new(QUIET, LONGEST),
                dirty: false,
            }),
            changes: AtomicU64::new(0),
            keeps: AtomicBool::new(false),
            born: Instant::now(),
        })))
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.0.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The value of the setting `key` (`display.mode`, `audio.volume.music`, the list is in the
    /// settings reference); `None` when there is no such setting.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<Value> {
        self.lock().config.get(key).cloned()
    }

    /// The number the setting `key` holds; 0 for a text or no such setting.
    #[must_use]
    pub fn number(&self, key: &str) -> f64 {
        match self.get(key) {
            Some(Value::Float(n)) => n,
            Some(Value::Int(n)) => n as f64,
            _ => 0.0,
        }
    }

    /// The text the setting `key` holds; empty for a number or no such setting.
    #[must_use]
    pub fn text(&self, key: &str) -> String {
        match self.get(key) {
            Some(Value::Text(text)) => text,
            _ => String::new(),
        }
    }

    /// Whether [`PlayerSettings::set`] would take `value` for `key`.
    #[must_use]
    pub fn takes(&self, key: &str, value: impl Into<Value>) -> bool {
        fit(&self.lock().config, key, value.into()).is_ok()
    }

    /// Changes the setting `key` for the person, at once; returns whether it was taken: `false`,
    /// and nothing changes, for no such setting or a value it does not allow. A whole number is
    /// taken for a setting that counts. The change holds for the run; it is there at the next
    /// start only when the game keeps this setting, which the answer does not say.
    pub fn set(&self, key: &str, value: impl Into<Value>) -> bool {
        let mut inner = self.lock();
        let Ok(value) = fit(&inner.config, key, value.into()) else {
            return false;
        };
        if inner.config.get(key) == Some(&value) {
            return true;
        }
        if inner.config.set(Layer::User, key, value).is_err() {
            return false;
        }
        if inner.file.is_some() && inner.kept.iter().any(|k| k == key) {
            inner.dirty = true;
            inner.debounce.mark(self.0.born.elapsed());
        }
        drop(inner);
        self.0.changes.fetch_add(1, Ordering::Release);
        true
    }

    /// How many changes there were.
    pub(crate) fn changes(&self) -> u64 {
        self.0.changes.load(Ordering::Acquire)
    }

    /// The loudness of the whole game, of its music and of its effects, 0 to 1.
    #[cfg(feature = "audio")]
    pub(crate) fn volumes(&self) -> [f32; 3] {
        ["master", "music", "effects"].map(|bus| {
            // A volume is 0 to 1.
            self.number(&format!("audio.volume.{bus}")) as f32
        })
    }

    /// Reads the person's choices from the file `path` and keeps them there from now on; the lines
    /// to say. No file is a person who chose nothing. A file that cannot be read or put aside is
    /// left alone, and this run keeps nothing. A game that keeps no setting looks at no file.
    pub(crate) fn keep_in(&self, path: &Path) -> Vec<String> {
        let mut guard = self.lock();
        let inner = &mut *guard;
        if inner.kept.is_empty() {
            return Vec::new();
        }
        let lines = inner.read_file(path);
        self.0.keeps.store(inner.file.is_some(), Ordering::Release);
        lines
    }

    /// Copies to `path` the file `old` of a game that had no id then (RR-26), when the game keeps
    /// settings and has no file yet; `old` is only read. A copy that fails is a person who chose
    /// nothing, until the next start.
    pub(crate) fn take_old(&self, path: &Path, old: &Path) {
        if self.lock().kept.is_empty() || path.exists() {
            return;
        }
        let Ok(Some(bytes)) = read_bounded(old) else {
            return;
        };
        if let Some(folder) = path.parent() {
            let _ = std::fs::create_dir_all(folder);
        }
        let _ = atlas_core::fs::write_atomically(path, &bytes);
    }

    /// Writes the file when a change waited long enough; the line of a write that failed.
    #[cfg(any(feature = "window", test))]
    pub(crate) fn save_due(&self) -> Option<String> {
        if !self.0.keeps.load(Ordering::Acquire) {
            return None;
        }
        let due = self.lock().debounce.due(self.0.born.elapsed());
        due.then(|| self.save()).flatten()
    }

    /// Writes the file when it does not hold the last change; the line of a write that failed,
    /// which is tried again at the next change and at the end of the run.
    pub(crate) fn save(&self) -> Option<String> {
        let mut guard = self.lock();
        let inner = &mut *guard;
        inner.debounce.saved();
        let (true, Some(file)) = (inner.dirty, inner.file.as_mut()) else {
            return None;
        };
        match file.write(&inner.config, &inner.kept) {
            Ok(()) => {
                inner.dirty = false;
                None
            }
            Err(reason) => Some(format!(
                "{WARNING}{SETTINGS_FILE} cannot be written ({reason}); the settings of this run are not kept yet"
            )),
        }
    }
}

impl Inner {
    /// [`PlayerSettings::keep_in`] of a game that keeps some settings.
    fn read_file(&mut self, path: &Path) -> Vec<String> {
        let mut file = KeptFile {
            path: path.to_owned(),
            text: None,
            unread: false,
        };
        let bytes = match read_bounded(path) {
            Ok(Some(bytes)) => bytes,
            Ok(None) => {
                self.file = Some(file);
                return Vec::new();
            }
            Err(error) => {
                return vec![format!(
                    "{WARNING}{SETTINGS_FILE} cannot be read ({error}); the game starts with its own settings and keeps no change"
                )];
            }
        };
        let (text, document) = match parsed(bytes) {
            Ok(read) => read,
            Err(reason) => {
                let bad = path.with_file_name(BAD_SETTINGS_FILE);
                return vec![match std::fs::rename(path, bad) {
                    Ok(()) => {
                        self.file = Some(file);
                        format!("{WARNING}{SETTINGS_FILE} is damaged ({reason}); it is kept as {BAD_SETTINGS_FILE} and the game starts with its own settings")
                    }
                    Err(error) => format!(
                        "{WARNING}{SETTINGS_FILE} is damaged ({reason}) and cannot be put aside ({error}); the game starts with its own settings and keeps no change"
                    ),
                }];
            }
        };
        let mut lines = Vec::new();
        let version = document.header.version;
        if version > VERSION {
            lines.push(format!(
                "{WARNING}{SETTINGS_FILE} is of a newer version of the game ({version}); what this one knows of it is used"
            ));
        }
        take(
            (&mut self.config, &self.kept),
            "",
            &document.value,
            &mut lines,
        );
        file.unread = !lines.is_empty();
        file.text = Some(text);
        self.file = Some(file);
        let more = lines.len().saturating_sub(MAX_LINES);
        if more > 0 {
            lines.truncate(MAX_LINES);
            lines.push(format!("{WARNING}{SETTINGS_FILE}: and {more} more"));
        }
        lines
    }
}

impl KeptFile {
    /// Writes the person's values of `config` for the settings `kept`, keeping the comments and
    /// the order of a file this version read whole.
    fn write(&mut self, config: &Config, kept: &[String]) -> Result<(), String> {
        let mut values = config.layer_values(Layer::User);
        values.retain(|key, _| kept.contains(key));
        let own = self.text.as_deref().filter(|_| !self.unread);
        let edited = config_document(&values, SETTINGS_FILE)
            .and_then(|document| update_text(SETTINGS_FILE, own, &document, &Limits::default()));
        let text = match edited {
            Ok(text) => text,
            Err(_) => config_text(&values, SETTINGS_FILE).map_err(|e| e.to_string())?,
        };
        if own == Some(text.as_str()) {
            return Ok(());
        }
        let write = |path: &Path, text: &str| {
            atlas_core::fs::write_atomically(path, text.as_bytes()).map_err(|e| e.to_string())
        };
        if let (true, Some(old)) = (self.unread, self.text.as_deref()) {
            write(&self.path.with_file_name(BAD_SETTINGS_FILE), old)?;
            self.unread = false;
            // The file is written fresh, not as an edit of what is aside now.
            self.text = None;
        }
        if let Some(folder) = self.path.parent() {
            std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
        }
        write(&self.path, &text)?;
        self.text = Some(text);
        Ok(())
    }
}

/// The bytes of the file `path`, one more than [`MAX_BYTES`] at most; `None` for no file.
fn read_bounded(path: &Path) -> std::io::Result<Option<Vec<u8>>> {
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
    Ok(Some(bytes))
}

/// The text and the document of a settings file, or why it is none.
fn parsed(bytes: Vec<u8>) -> Result<(String, Document), String> {
    if bytes.len() as u64 > MAX_BYTES {
        return Err(format!("it is larger than {MAX_BYTES} bytes"));
    }
    let text = String::from_utf8(bytes).map_err(|_| "it is not text".to_owned())?;
    let document =
        atlas_format::parse(SETTINGS_FILE, &text, &Limits::default()).map_err(|e| e.to_string())?;
    let kind = &document.header.doc_type;
    if kind != DOCUMENT || !matches!(document.value, Written::Struct(_)) {
        return Err(format!("it is not a `{DOCUMENT}` document of settings"));
    }
    Ok((text, document))
}

/// Takes every value under `value`, whose key is `key`, that a setting of `kept` allows as the
/// person's; a line for each it leaves out.
fn take(
    (config, kept): (&mut Config, &[String]),
    key: &str,
    value: &Written,
    lines: &mut Vec<String>,
) {
    let read = match value {
        Written::Struct(fields) => {
            for (name, inner) in fields {
                let key = if key.is_empty() {
                    name.clone()
                } else {
                    format!("{key}.{name}")
                };
                take((&mut *config, kept), &key, inner, lines);
            }
            return;
        }
        Written::Bool(b) => Some(Value::Bool(*b)),
        Written::Int(n) => Some(Value::Int(*n)),
        Written::UInt(n) => i64::try_from(*n).ok().map(Value::Int),
        Written::Float(n) => Some(Value::Float(*n)),
        Written::Str(text) => Some(Value::Text(text.clone())),
        Written::Null | Written::List(_) => None,
    };
    let taken = read
        .ok_or_else(|| "it holds no single value".to_owned())
        .and_then(|value| fit(config, key, value))
        .and_then(|value| {
            if kept.iter().any(|k| k == key) {
                Ok(value)
            } else {
                Err("the game does not keep this setting".to_owned())
            }
        })
        .and_then(|value| {
            config
                .set(Layer::User, key, value)
                .map_err(|e| e.to_string())
        });
    if let Err(reason) = taken {
        let key: String = key.chars().take(MAX_TEXT).collect();
        lines.push(format!(
            "{WARNING}{SETTINGS_FILE}: `{key}` is left out: {reason}"
        ));
    }
}

/// `value` as the setting `key` holds it, or why it does not.
fn fit(config: &Config, key: &str, value: Value) -> Result<Value, String> {
    let Some(spec) = config.spec(key) else {
        return Err("there is no such setting".to_owned());
    };
    let value = match (spec.default_value(), value) {
        (Value::Int(_), Value::Float(n)) if n.fract() == 0.0 && n.abs() <= f64::from(u32::MAX) => {
            Value::Int(n as i64)
        }
        (_, value) => value,
    };
    if matches!(&value, Value::Text(text) if text.len() > MAX_TEXT) {
        return Err(format!("the text is longer than {MAX_TEXT} bytes"));
    }
    config
        .check(Layer::User, key, value)
        .map_err(|e| e.to_string())
}

/// The scripts' side of the settings (`atlas_script_as::RunSettings`).
#[cfg(any(feature = "scripts", feature = "lua"))]
mod scripts {
    use atlas_config::Value;
    use atlas_script_as::{RunSettings, SettingValue};

    use super::PlayerSettings;

    /// A script's value as a setting holds it.
    fn value(value: &SettingValue) -> Value {
        match value {
            SettingValue::Number(n) => Value::Float(*n),
            SettingValue::Text(text) => Value::Text(text.clone()),
        }
    }

    impl RunSettings for PlayerSettings {
        fn setting(&self, name: &str) -> Option<SettingValue> {
            match self.get(name)? {
                Value::Text(text) => Some(SettingValue::Text(text)),
                Value::Bool(_) => None,
                Value::Int(_) | Value::Float(_) => Some(SettingValue::Number(self.number(name))),
            }
        }

        fn takes(&self, name: &str, wanted: &SettingValue) -> bool {
            PlayerSettings::takes(self, name, value(wanted))
        }

        fn send(&self, writes: Vec<(String, SettingValue)>) {
            for (name, wanted) in writes {
                self.set(&name, value(&wanted));
            }
        }
    }
}

#[cfg(test)]
#[path = "player_settings_tests.rs"]
mod tests;
