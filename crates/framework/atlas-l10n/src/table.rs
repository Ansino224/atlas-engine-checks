//! String tables: one `.atl` catalogue per locale, key to message.

use std::collections::BTreeMap;

use atlas_core::{err, AtlasError, Result};
use atlas_format::{Document, Limits};
use atlas_reflect::Value;

use crate::errors::{DUPLICATE_KEY, TABLE_INVALID};
use crate::pattern::Pattern;
use crate::Locale;

/// The document type of a string table.
const DOC_TYPE: &str = "catalogue"; // fixed: the document type of a string table
/// The version of the catalogue document this build reads and writes.
const VERSION: u32 = 1; // fixed: version 1 of the catalogue document

/// One message: a single text, or a plural pair (`one` optional, `other` required).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    /// A text without plural forms.
    Text(Pattern),
    /// A text with plural forms.
    Plural {
        /// The form for the singular count; without it, `other` is used for every count.
        one: Option<Pattern>,
        /// The form for every other count.
        other: Pattern,
    },
}

impl Message {
    /// A message with one text.
    ///
    /// # Errors
    /// `ATL-L10N-0006` when a placeholder is malformed.
    pub fn text(source: &str) -> Result<Self> {
        Pattern::parse(source).map(Self::Text)
    }

    /// A plural message with its `other` form and an optional `one` form.
    ///
    /// # Errors
    /// `ATL-L10N-0006` when a placeholder of either form is malformed.
    pub fn plural(one: Option<&str>, other: &str) -> Result<Self> {
        Ok(Self::Plural {
            one: one.map(Pattern::parse).transpose()?,
            other: Pattern::parse(other)?,
        })
    }
}

/// The messages of one locale, sorted by key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StringTable {
    locale: Locale,
    messages: BTreeMap<String, Message>,
}

impl StringTable {
    /// An empty table for a locale.
    #[must_use]
    pub fn new(locale: Locale) -> Self {
        Self {
            locale,
            messages: BTreeMap::new(),
        }
    }

    /// Adds a message. A key is lowercase letters, digits and underscores, separated by dots; a
    /// key that is already present is a coded error.
    ///
    /// # Errors
    /// `ATL-L10N-0004` for a key that is not valid, `ATL-L10N-0005` for a key already present.
    pub fn insert(&mut self, key: &str, message: Message) -> Result<()> {
        if !is_key(key) {
            return Err(invalid(
                &self.locale.to_string(),
                &format!("key {key:?} is not valid: a key is lowercase letters, digits and underscores, separated by dots"),
            ));
        }
        if self.messages.contains_key(key) {
            return Err(err!(DUPLICATE_KEY, key = key, locale = self.locale));
        }
        self.messages.insert(key.to_owned(), message);
        Ok(())
    }

    /// Reads a catalogue document: the header `//! atlas catalogue 1`, then one struct with a
    /// `locale` text and a `messages` list. Each message is `{ key, text }` or
    /// `{ key, other }` with an optional `one`. Syntax problems keep the codes of the format.
    ///
    /// # Errors
    /// The codes of the format reader (`ATL-FORMAT`) for syntax, `ATL-L10N-0002` for an unsupported
    /// locale, `ATL-L10N-0004` for a shape problem, `ATL-L10N-0005` for a duplicate key and
    /// `ATL-L10N-0006` for a malformed placeholder.
    pub fn parse(file: &str, text: &str) -> Result<Self> {
        let document = atlas_format::parse(file, text, &Limits::default())?;
        let header = &document.header;
        if header.doc_type != DOC_TYPE {
            return Err(invalid(file, "the document type is not `catalogue`"));
        }
        if header.version != VERSION {
            return Err(invalid(file, "this build reads catalogue version 1 only"));
        }
        let Value::Struct(fields) = &document.value else {
            return Err(invalid(file, "the content is not one struct"));
        };
        let mut locale = None;
        let mut messages = None;
        for (name, value) in fields {
            match (name.as_str(), value) {
                ("locale", Value::Str(tag)) => locale = Some(Locale::parse(tag)?),
                ("messages", Value::List(items)) => messages = Some(items),
                ("locale" | "messages", _) => {
                    return Err(invalid(file, "`locale` is a text and `messages` a list"))
                }
                (other, _) => {
                    return Err(invalid(file, &format!("the field `{other}` is not known")))
                }
            }
        }
        let locale = locale.ok_or_else(|| invalid(file, "the field `locale` is missing"))?;
        let messages = messages.ok_or_else(|| invalid(file, "the field `messages` is missing"))?;

        let mut table = Self::new(locale);
        for item in messages {
            let Value::Struct(parts) = item else {
                return Err(invalid(
                    file,
                    "each message is a struct with `key` and `text`, or `key` and `other`",
                ));
            };
            let (mut key, mut text, mut one, mut other) = (None, None, None, None);
            for (name, value) in parts {
                let Value::Str(value) = value else {
                    return Err(invalid(
                        file,
                        &format!("the field `{name}` of a message is a text"),
                    ));
                };
                match name.as_str() {
                    "key" => key = Some(value.as_str()),
                    "text" => text = Some(value.as_str()),
                    "one" => one = Some(value.as_str()),
                    "other" => other = Some(value.as_str()),
                    unknown => {
                        return Err(invalid(
                            file,
                            &format!("the field `{unknown}` is not known"),
                        ))
                    }
                }
            }
            let key = key.ok_or_else(|| invalid(file, "a message has no `key`"))?;
            let message = match (text, one, other) {
                (Some(text), None, None) => Message::text(text)?,
                (None, one, Some(other)) => Message::plural(one, other)?,
                _ => {
                    return Err(invalid(
                        file,
                        "a message has `text`, or `other` with an optional `one`, and not both",
                    ))
                }
            };
            table.insert(key, message)?;
        }
        Ok(table)
    }

    /// Writes the canonical catalogue text: keys sorted, one message per line.
    ///
    /// # Errors
    /// The codes of the format writer when it refuses the document.
    pub fn to_text(&self) -> Result<String> {
        let messages = self
            .messages
            .iter()
            .map(|(key, message)| message_value(key, message))
            .collect();
        let value = Value::Struct(vec![
            ("locale".to_owned(), Value::Str(self.locale.to_string())),
            ("messages".to_owned(), Value::List(messages)),
        ]);
        atlas_format::to_text(&Document::new(DOC_TYPE, VERSION, value))
    }

    /// The locale of the table.
    #[must_use]
    pub fn locale(&self) -> &Locale {
        &self.locale
    }

    /// The message of a key.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Message> {
        self.messages.get(key)
    }

    /// Number of messages.
    #[must_use]
    pub fn len(&self) -> usize {
        self.messages.len()
    }

    /// Whether the table has no message.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.messages.is_empty()
    }
}

fn message_value(key: &str, message: &Message) -> Value {
    let mut fields = vec![("key".to_owned(), Value::Str(key.to_owned()))];
    match message {
        Message::Text(pattern) => {
            fields.push(("text".to_owned(), Value::Str(pattern.source().to_owned())));
        }
        Message::Plural { one, other } => {
            if let Some(one) = one {
                fields.push(("one".to_owned(), Value::Str(one.source().to_owned())));
            }
            fields.push(("other".to_owned(), Value::Str(other.source().to_owned())));
        }
    }
    Value::Struct(fields)
}

fn is_key(key: &str) -> bool {
    !key.is_empty()
        && key.split('.').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        })
}

fn invalid(file: &str, reason: &str) -> AtlasError {
    err!(TABLE_INVALID, file = file, reason = reason)
}
