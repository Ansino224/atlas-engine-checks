//! The calls of a script that read and change the settings of the person who plays (runtime
//! robustness RR-2), the same for the `.as` and Lua scripts: the options screen of a game.
//!
//! - `setting_set_number(name, number)` and `setting_set_text(name, text)` change a setting
//!   (`audio.volume.music`, `display.mode`; the list is in the settings reference) and return
//!   whether it was taken: refused (`false`, nothing changes) for a name that is no setting, a
//!   value it does not allow, and in a run without settings. Taken, it holds for the run, whether
//!   or not the game keeps it for the next start (`player_settings` of the project): the call does
//!   not say which, and never fails for it.
//! - `setting_number(name)` is the number a setting holds (`0` for a text or no such setting) and
//!   `setting_is(name, text)` whether it holds that text, both at the start of the call.
//!
//! The changes of a call wait in [`SettingWrites`] and reach [`RunSettings::send`] in call order
//! only when it ends well; the calls after it see them. What a setting holds is the person's, not
//! the game's: a simulation that depends on it is another one on every machine.

/// What a setting holds, as a script says it.
#[derive(Clone, Debug, PartialEq)]
pub enum SettingValue {
    /// A number.
    Number(f64),
    /// A text (the name of a choice).
    Text(String),
}

/// The settings of a run, as scripts read and change them.
pub trait RunSettings {
    /// What the setting `name` holds now; `None` when there is no such setting.
    fn setting(&self, name: &str) -> Option<SettingValue>;
    /// Whether the setting `name` allows `value`.
    fn takes(&self, name: &str, value: &SettingValue) -> bool;
    /// The changes of a call that ended well, in call order (each one allowed).
    fn send(&self, writes: Vec<(String, SettingValue)>);
}

/// The number `setting_number(name)` answers from `settings` (`0` without settings).
#[must_use]
pub fn read_setting(settings: Option<&dyn RunSettings>, name: &str) -> f64 {
    match settings.and_then(|s| s.setting(name)) {
        Some(SettingValue::Number(n)) => n,
        _ => 0.0,
    }
}

/// What `setting_is(name, text)` answers from `settings` (`false` without settings).
#[must_use]
pub fn setting_is(settings: Option<&dyn RunSettings>, name: &str, text: &str) -> bool {
    matches!(settings.and_then(|s| s.setting(name)), Some(SettingValue::Text(t)) if t == text)
}

/// The changes of one call, waiting until it ends well.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SettingWrites(Vec<(String, SettingValue)>);

impl SettingWrites {
    /// Takes the change of the setting `name` to `value` when `settings` allow it; returns whether
    /// it was taken.
    pub fn set(
        &mut self,
        settings: Option<&dyn RunSettings>,
        name: &str,
        value: SettingValue,
    ) -> bool {
        let taken = settings.is_some_and(|s| s.takes(name, &value));
        if taken {
            self.0.push((name.to_owned(), value));
        }
        taken
    }

    /// Forgets the changes of the last call (one that failed sends none).
    pub fn clear(&mut self) {
        self.0.clear();
    }

    /// Sends the changes of a call that ended well to `settings`, if it took any.
    pub fn send(&mut self, settings: Option<&dyn RunSettings>) {
        if let (Some(settings), false) = (settings, self.0.is_empty()) {
            settings.send(std::mem::take(&mut self.0));
        }
    }
}
