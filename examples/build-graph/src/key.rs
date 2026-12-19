//! Cache keys: a task's input turned into bytes, field by field, so that nothing can be left out.
//!
//! Unity's importers declare their dependencies and version by hand, and a forgotten input is a
//! stale cache that nobody notices. Here an input type is declared through [`task_input!`], which
//! writes the struct **and** its key from the same field list: a field cannot exist without being
//! part of the key, and the field names are part of the key too, so renaming or reordering
//! changes it. (A derive macro would do the same; this prototype uses a declarative macro to
//! avoid a procedure-macro dependency.)

use atlas_history::Hash;

/// Builds the bytes of a key. Every write is length- or type-framed, so two different sequences
/// of values can never produce the same bytes.
#[derive(Debug, Default)]
pub struct KeyWriter {
    bytes: Vec<u8>,
}

impl KeyWriter {
    /// Starts an empty key.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends a 64-bit integer.
    pub fn write_u64(&mut self, value: u64) {
        self.bytes.extend_from_slice(&value.to_le_bytes());
    }

    /// Appends bytes with their length.
    pub fn write_bytes(&mut self, bytes: &[u8]) {
        self.write_u64(bytes.len() as u64);
        self.bytes.extend_from_slice(bytes);
    }

    /// Appends text with its length.
    pub fn write_str(&mut self, text: &str) {
        self.write_bytes(text.as_bytes());
    }

    /// The bytes written so far.
    #[must_use]
    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
}

/// A value that can be part of a task's cache key.
pub trait CacheKey {
    /// Appends the value to the key.
    fn write_key(&self, writer: &mut KeyWriter);

    /// The key bytes of this value alone.
    fn key_bytes(&self) -> Vec<u8> {
        let mut writer = KeyWriter::new();
        self.write_key(&mut writer);
        writer.into_bytes()
    }
}

macro_rules! integer_keys {
    ($($t:ty),+) => {$(
        impl CacheKey for $t {
            fn write_key(&self, writer: &mut KeyWriter) {
                writer.write_u64(u64::try_from(*self).unwrap_or(u64::MAX));
            }
        }
    )+};
}
integer_keys!(u8, u16, u32, u64, usize);

impl CacheKey for i64 {
    fn write_key(&self, writer: &mut KeyWriter) {
        writer.write_u64(u64::from_le_bytes(self.to_le_bytes()));
    }
}

impl CacheKey for bool {
    fn write_key(&self, writer: &mut KeyWriter) {
        writer.write_u64(u64::from(*self));
    }
}

impl CacheKey for f64 {
    /// Canonical bits (ADR 0025): one NaN, and `-0.0` is `+0.0`.
    fn write_key(&self, writer: &mut KeyWriter) {
        let bits = if self.is_nan() {
            0x7ff8_0000_0000_0000
        } else if *self == 0.0 {
            0
        } else {
            self.to_bits()
        };
        writer.write_u64(bits);
    }
}

impl CacheKey for str {
    fn write_key(&self, writer: &mut KeyWriter) {
        writer.write_str(self);
    }
}

impl CacheKey for String {
    fn write_key(&self, writer: &mut KeyWriter) {
        writer.write_str(self);
    }
}

impl CacheKey for Hash {
    fn write_key(&self, writer: &mut KeyWriter) {
        writer.write_bytes(self.to_string().as_bytes());
    }
}

impl<T: CacheKey> CacheKey for Vec<T> {
    fn write_key(&self, writer: &mut KeyWriter) {
        writer.write_u64(self.len() as u64);
        for item in self {
            item.write_key(writer);
        }
    }
}

impl<T: CacheKey> CacheKey for Option<T> {
    fn write_key(&self, writer: &mut KeyWriter) {
        match self {
            Some(value) => {
                writer.write_u64(1);
                value.write_key(writer);
            }
            None => writer.write_u64(0),
        }
    }
}

/// Declares the input type of a task: the struct and its [`CacheKey`] come from one field list,
/// so a field can never be left out of the key.
#[macro_export]
macro_rules! task_input {
    ($(#[$meta:meta])* $vis:vis struct $name:ident { $($(#[$fmeta:meta])* $field_vis:vis $field:ident : $ty:ty),* $(,)? }) => {
        $(#[$meta])*
        #[derive(Clone, Debug)]
        $vis struct $name { $($(#[$fmeta])* $field_vis $field: $ty),* }

        impl $crate::key::CacheKey for $name {
            fn write_key(&self, writer: &mut $crate::key::KeyWriter) {
                writer.write_str(stringify!($name));
                $(
                    writer.write_str(stringify!($field));
                    $crate::key::CacheKey::write_key(&self.$field, writer);
                )*
            }
        }
    };
}

#[cfg(test)]
mod tests {
    use atlas_history::Hash;

    use super::CacheKey;

    task_input! {
        struct Texture {
            source: Hash,
            width: u32,
            format: String,
            mips: bool,
            scale: f64,
            tags: Vec<String>,
            note: Option<u8>,
        }
    }

    type Change = (&'static str, Box<dyn Fn(&mut Texture)>);

    fn base() -> Texture {
        Texture {
            source: Hash::of(b"pixels"),
            width: 512,
            format: "bc7".into(),
            mips: true,
            scale: 1.0,
            tags: vec!["a".into(), "b".into()],
            note: None,
        }
    }

    #[test]
    fn changing_any_single_field_changes_the_key() {
        let key = base().key_bytes();
        assert_eq!(key, base().key_bytes(), "same input, same key");
        let changes: Vec<Change> = vec![
            ("source", Box::new(|t| t.source = Hash::of(b"other"))),
            ("width", Box::new(|t| t.width = 513)),
            ("format", Box::new(|t| t.format = "bc1".into())),
            ("mips", Box::new(|t| t.mips = false)),
            ("scale", Box::new(|t| t.scale = 1.000_000_1)),
            ("tags element", Box::new(|t| t.tags[1] = "c".into())),
            ("tags length", Box::new(|t| t.tags.push("c".into()))),
            ("note", Box::new(|t| t.note = Some(0))),
        ];
        for (name, change) in changes {
            let mut input = base();
            change(&mut input);
            assert_ne!(input.key_bytes(), key, "{name} must be part of the key");
        }
    }

    #[test]
    fn where_one_value_ends_and_the_next_begins_is_part_of_the_key() {
        task_input! { struct Two { first: String, second: String } }
        let key = |a: &str, b: &str| {
            Two {
                first: a.into(),
                second: b.into(),
            }
            .key_bytes()
        };
        assert_ne!(key("ab", "c"), key("a", "bc"));
        assert_ne!(key("", "a"), key("a", ""));
    }

    #[test]
    fn the_name_of_the_type_and_of_the_fields_are_part_of_the_key() {
        task_input! { struct A { value: u32 } }
        task_input! { struct B { value: u32 } }
        task_input! { struct C { other: u32 } }
        assert_ne!(A { value: 1 }.key_bytes(), B { value: 1 }.key_bytes());
        assert_ne!(A { value: 1 }.key_bytes(), C { other: 1 }.key_bytes());
    }

    #[test]
    fn floats_use_canonical_bits() {
        let key = |scale: f64| Texture { scale, ..base() }.key_bytes();
        assert_eq!(key(f64::NAN), key(f64::from_bits(f64::NAN.to_bits() ^ 3)));
        assert_eq!(key(0.0), key(-0.0));
        assert_ne!(key(0.0), key(f64::MIN_POSITIVE));
    }
}
