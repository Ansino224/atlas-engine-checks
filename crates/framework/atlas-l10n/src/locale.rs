//! Locales: the BCP 47 subset the engine supports.

use std::fmt;

use atlas_core::{err, Result};

use crate::errors::LOCALE_INVALID;

/// The languages with plural rules in version 0 (the two languages of the Studio, ADR 0018).
const SUPPORTED: &[&str] = &["en", "es"]; // fixed: the languages of version 0

/// A locale: a language, optionally with a region (`en`, `es-MX`).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Locale {
    language: String,
    region: Option<String>,
}

impl Locale {
    /// Parses a tag: two lowercase letters for the language, then optionally a dash and two
    /// uppercase letters for the region. Only the supported languages are accepted.
    ///
    /// # Errors
    /// `ATL-L10N-0001` for a malformed tag, `ATL-L10N-0002` for a language other than `en` or `es`.
    pub fn parse(text: &str) -> Result<Self> {
        let (language, region) = match text.split_once('-') {
            Some((language, region)) => (language, Some(region)),
            None => (text, None),
        };
        if !(language.len() == 2 && language.bytes().all(|b| b.is_ascii_lowercase())) {
            return Err(err!(
                LOCALE_INVALID,
                text = text,
                reason = "the language is two lowercase letters"
            ));
        }
        if let Some(region) = region {
            if !(region.len() == 2 && region.bytes().all(|b| b.is_ascii_uppercase())) {
                return Err(err!(
                    LOCALE_INVALID,
                    text = text,
                    reason = "the region is two uppercase letters"
                ));
            }
        }
        if !SUPPORTED.contains(&language) {
            return Err(err!(
                crate::errors::LOCALE_UNSUPPORTED,
                locale = text,
                supported = "en, es"
            ));
        }
        Ok(Self {
            language: language.to_owned(),
            region: region.map(str::to_owned),
        })
    }

    /// The English locale, the default of a translator.
    #[must_use]
    pub(crate) fn english() -> Self {
        Self {
            language: "en".to_owned(),
            region: None,
        }
    }

    /// The pseudo-locale `qps`: no catalogue of its own; every message is the English text
    /// rendered in the pseudo style (see [`crate::pseudo`]). `parse` does not accept it.
    #[must_use]
    pub fn pseudo() -> Self {
        Self {
            language: "qps".to_owned(),
            region: None,
        }
    }

    /// Whether this is the pseudo-locale.
    #[must_use]
    pub fn is_pseudo(&self) -> bool {
        self.language == "qps"
    }

    /// The language, lowercase (`es`).
    #[must_use]
    pub fn language(&self) -> &str {
        &self.language
    }

    /// The region, uppercase (`MX`), if the tag has one.
    #[must_use]
    pub fn region(&self) -> Option<&str> {
        self.region.as_deref()
    }

    /// The locales tried in order: this one, its language alone, then `en`. A locale that has no
    /// region has no step for it, and `en` appears once.
    #[must_use]
    pub fn fallback_chain(&self) -> Vec<Locale> {
        let mut chain = vec![self.clone()];
        if self.region.is_some() {
            chain.push(Self {
                language: self.language.clone(),
                region: None,
            });
        }
        if self.language != "en" {
            chain.push(Self {
                language: "en".to_owned(),
                region: None,
            });
        }
        chain
    }
}

impl fmt::Display for Locale {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.language)?;
        if let Some(region) = &self.region {
            write!(f, "-{region}")?;
        }
        Ok(())
    }
}
