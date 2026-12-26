//! Labels: a key with named arguments, resolved to text through a [`Translator`] and cached.

use crate::{Locale, Translator};

/// A message key with its named arguments. A label resolves to text and keeps that text until
/// the translator's version or the locale changes.
#[derive(Debug)]
pub struct Label {
    key: String,
    args: Vec<(String, String)>,
    cache: Option<Cached>,
    resolutions: u64,
}

#[derive(Debug)]
struct Cached {
    version: u64,
    locale: Locale,
    text: String,
}

impl Label {
    /// A label for a key, with no arguments.
    #[must_use]
    pub fn new(key: &str) -> Self {
        Self {
            key: key.to_owned(),
            args: Vec::new(),
            cache: None,
            resolutions: 0,
        }
    }

    /// Adds a named argument.
    #[must_use]
    pub fn with_arg(mut self, name: &str, value: &str) -> Self {
        self.args.push((name.to_owned(), value.to_owned()));
        self
    }

    /// The key of the label.
    #[must_use]
    pub fn key(&self) -> &str {
        &self.key
    }

    /// How many times the text was computed (not how many times it was asked for).
    #[must_use]
    pub fn resolutions(&self) -> u64 {
        self.resolutions
    }

    /// The text of the label in a locale. The text is computed again only when the translator's
    /// version or the locale differs from the one the text was computed for; a missing key
    /// shows the key.
    pub fn resolve(&mut self, translator: &Translator, locale: &Locale) -> &str {
        let version = translator.version();
        let stale = !matches!(
            &self.cache,
            Some(cached) if cached.version == version && cached.locale == *locale
        );
        if stale {
            let args: Vec<(&str, &str)> = self
                .args
                .iter()
                .map(|(name, value)| (name.as_str(), value.as_str()))
                .collect();
            let text = translator.display(locale, &self.key, &args);
            self.cache = Some(Cached {
                version,
                locale: locale.clone(),
                text,
            });
            self.resolutions = self.resolutions.saturating_add(1);
        }
        self.cache
            .as_ref()
            .map_or("", |cached| cached.text.as_str())
    }
}
