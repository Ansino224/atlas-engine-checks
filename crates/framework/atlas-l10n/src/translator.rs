//! The translator: string tables per locale, the fallback chain, and lookup with arguments.

use std::collections::BTreeMap;

use atlas_core::{err, Result};

use crate::errors::MISSING_KEY;
use crate::plural::{cardinal, PluralCategory};
use crate::table::Message;
use crate::{Locale, StringTable};

/// Holds one table per locale and translates keys through the fallback chain: the requested
/// locale, then its language, then `en`. The text comes from the first table that has the key,
/// and its plural form is chosen with the rules of that table's locale.
#[derive(Debug)]
pub struct Translator {
    tables: BTreeMap<Locale, StringTable>,
    locale: Locale,
    pseudo: bool,
    version: u64,
}

impl Default for Translator {
    fn default() -> Self {
        Self::new()
    }
}

impl Translator {
    /// A translator with no table, in English, without the pseudo option.
    #[must_use]
    pub fn new() -> Self {
        Self {
            tables: BTreeMap::new(),
            locale: Locale::english(),
            pseudo: false,
            version: 0,
        }
    }

    /// Adds the table of its locale, returning the table it replaces, if any.
    pub fn insert(&mut self, table: StringTable) -> Option<StringTable> {
        self.bump();
        self.tables.insert(table.locale().clone(), table)
    }

    /// Parses a catalogue and adds it. A failed load changes nothing.
    ///
    /// # Errors
    /// The codes of [`StringTable::parse`].
    pub fn load(&mut self, file: &str, text: &str) -> Result<()> {
        let table = StringTable::parse(file, text)?;
        self.insert(table);
        Ok(())
    }

    /// The current locale, the one a UI renders in and `Label::resolve` reads by default.
    #[must_use]
    pub fn locale(&self) -> &Locale {
        &self.locale
    }

    /// Sets the current locale. Setting the locale it already has changes nothing.
    pub fn set_locale(&mut self, locale: Locale) {
        if self.locale != locale {
            self.locale = locale;
            self.bump();
        }
    }

    /// Whether every message is rendered through the pseudo-locale, whatever the locale.
    #[must_use]
    pub fn pseudo(&self) -> bool {
        self.pseudo
    }

    /// Turns the pseudo option on or off, to check a UI for truncation without a translation.
    pub fn set_pseudo(&mut self, on: bool) {
        if self.pseudo != on {
            self.pseudo = on;
            self.bump();
        }
    }

    /// The version: a counter that moves on every successful load or replace of a catalogue, and
    /// on every change of the locale or of the pseudo option. A UI polls it to know it must
    /// redraw (the hot reload hook: the file watcher is not part of this crate). A failed load
    /// does not move it.
    #[must_use]
    pub fn version(&self) -> u64 {
        self.version
    }

    fn bump(&mut self) {
        self.version = self.version.saturating_add(1);
    }

    /// The text of a key for a locale, with the named arguments put in. A plural message gives its
    /// `other` form here.
    ///
    /// # Errors
    /// `ATL-L10N-0003` when no table of the chain has the key, `ATL-L10N-0006` or `ATL-L10N-0007`
    /// for a placeholder that is malformed or whose argument is not given.
    pub fn translate(&self, locale: &Locale, key: &str, args: &[(&str, &str)]) -> Result<String> {
        self.lookup(locale, key, args, None)
    }

    /// The text of a key for a count. The count is the argument `count`; an `args` entry named
    /// `count` is ignored.
    ///
    /// # Errors
    /// The same codes as [`Translator::translate`].
    pub fn translate_plural(
        &self,
        locale: &Locale,
        key: &str,
        count: i64,
        args: &[(&str, &str)],
    ) -> Result<String> {
        self.lookup(locale, key, args, Some(count))
    }

    /// The text to show: the translation, or the key itself when there is none or it fails.
    #[must_use]
    pub fn display(&self, locale: &Locale, key: &str, args: &[(&str, &str)]) -> String {
        self.translate(locale, key, args)
            .unwrap_or_else(|_| key.to_owned())
    }

    fn lookup(
        &self,
        locale: &Locale,
        key: &str,
        args: &[(&str, &str)],
        count: Option<i64>,
    ) -> Result<String> {
        // The pseudo option renders every locale through the transform; the pseudo-locale does so too.
        let pseudo = self.pseudo || locale.is_pseudo();
        for candidate in locale.fallback_chain() {
            let Some(message) = self.tables.get(&candidate).and_then(|table| table.get(key)) else {
                continue;
            };
            return render(message, &candidate, key, args, count, pseudo);
        }
        Err(err!(MISSING_KEY, key = key, locale = locale))
    }
}

fn render(
    message: &Message,
    locale: &Locale,
    key: &str,
    args: &[(&str, &str)],
    count: Option<i64>,
    pseudo: bool,
) -> Result<String> {
    let pattern = match (message, count) {
        (Message::Text(pattern), _) | (Message::Plural { other: pattern, .. }, None) => pattern,
        (Message::Plural { one, other }, Some(count)) => match (cardinal(locale, count), one) {
            (PluralCategory::One, Some(one)) => one,
            _ => other,
        },
    };
    let pseudo_pattern;
    let pattern = if pseudo {
        pseudo_pattern = pattern.pseudo()?;
        &pseudo_pattern
    } else {
        pattern
    };
    let Some(count) = count else {
        return pattern.format(key, args);
    };
    let count_text = count.to_string();
    let mut all = Vec::with_capacity(args.len() + 1);
    all.push(("count", count_text.as_str()));
    all.extend_from_slice(args);
    pattern.format(key, &all)
}
