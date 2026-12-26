//! Property paths: `inner.x`, `tags[2]`, `a.b[1].c`.

use std::fmt;

use atlas_core::{AtlasError, Result};

use crate::{Reflect, Value};

/// Step of a path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Segment {
    /// Field by name.
    Field(String),
    /// Element by position.
    Index(usize),
}

/// Already-parsed property path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Path {
    segments: Vec<Segment>,
}

fn bad(path: &str, why: &str) -> AtlasError {
    AtlasError::InvalidArgument(format!("invalid path `{path}`: {why}"))
}

impl Path {
    /// Parses a path of the form `field.sub[3].other` (or `[0]` to start with an index).
    ///
    /// # Errors
    /// `InvalidArgument` if the syntax is not valid.
    pub fn parse(text: &str) -> Result<Self> {
        let mut segments = Vec::new();
        let mut chars = text.char_indices().peekable();
        let mut expect_name = true;
        while let Some(&(start, c)) = chars.peek() {
            match c {
                '[' => {
                    chars.next();
                    let digits_start = start + 1;
                    let end = loop {
                        match chars.next() {
                            Some((i, ']')) => break i,
                            Some((_, d)) if d.is_ascii_digit() => {}
                            _ => return Err(bad(text, "malformed index")),
                        }
                    };
                    let digits = &text[digits_start..end];
                    let index = digits.parse().map_err(|_| bad(text, "malformed index"))?;
                    segments.push(Segment::Index(index));
                    expect_name = false;
                    if matches!(chars.peek(), Some(&(_, d)) if d != '.' && d != '[') {
                        return Err(bad(text, "unexpected character after index"));
                    }
                }
                '.' if !segments.is_empty() && !expect_name => {
                    chars.next();
                    expect_name = true;
                    if !matches!(chars.peek(), Some(&(_, d)) if d.is_ascii_alphabetic() || d == '_')
                    {
                        return Err(bad(text, "a field name must follow `.`"));
                    }
                }
                c if expect_name && (c.is_ascii_alphabetic() || c == '_') => {
                    let mut end = start;
                    while let Some(&(i, d)) = chars.peek() {
                        if d.is_ascii_alphanumeric() || d == '_' {
                            end = i + d.len_utf8();
                            chars.next();
                        } else {
                            break;
                        }
                    }
                    segments.push(Segment::Field(text[start..end].to_string()));
                    expect_name = false;
                    if matches!(chars.peek(), Some(&(_, d)) if d != '.' && d != '[') {
                        return Err(bad(text, "unexpected character after name"));
                    }
                }
                _ => return Err(bad(text, "unexpected character")),
            }
        }
        if segments.is_empty() {
            return Err(bad(text, "empty path"));
        }
        Ok(Self { segments })
    }

    /// Steps of the path.
    #[must_use]
    pub fn segments(&self) -> &[Segment] {
        &self.segments
    }
}

impl fmt::Display for Path {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, segment) in self.segments.iter().enumerate() {
            match segment {
                Segment::Field(name) if i == 0 => write!(f, "{name}")?,
                Segment::Field(name) => write!(f, ".{name}")?,
                Segment::Index(index) => write!(f, "[{index}]")?,
            }
        }
        Ok(())
    }
}

fn missing(path: &Path, segment: &Segment) -> AtlasError {
    AtlasError::NotFound(format!("`{path}`: nothing at {segment:?}"))
}

/// Reads the value the path points to.
///
/// # Errors
/// `InvalidArgument` if the path is not valid and `NotFound` if it points to nothing.
pub fn get_path(root: &dyn Reflect, path: &str) -> Result<Value> {
    let path = Path::parse(path)?;
    let mut current = root;
    for segment in path.segments() {
        let next = match segment {
            Segment::Field(name) => current.field(name),
            Segment::Index(index) => current.index(*index),
        };
        current = next.ok_or_else(|| missing(&path, segment))?;
    }
    Ok(current.to_value())
}

/// Writes a value to the property the path points to.
///
/// # Errors
/// `InvalidArgument` if the path is not valid or the value does not fit; `NotFound` if it
/// points to nothing.
pub fn set_path(root: &mut dyn Reflect, path: &str, value: &Value) -> Result<()> {
    let path = Path::parse(path)?;
    let mut current = root;
    for segment in path.segments() {
        let next = match segment {
            Segment::Field(name) => current.field_mut(name),
            Segment::Index(index) => current.index_mut(*index),
        };
        current = next.ok_or_else(|| missing(&path, segment))?;
    }
    current.apply(value)
}

#[cfg(test)]
mod tests {
    use atlas_core::AtlasError;

    use super::{get_path, set_path, Path, Segment};
    use crate::{reflect, Value};

    #[derive(Debug, Default)]
    struct Inner {
        x: f64,
    }
    reflect!(Inner { x: f64 });

    #[derive(Debug, Default)]
    struct Tower {
        height: f64,
        inner: Inner,
        tags: Vec<u32>,
        children: Vec<Inner>,
    }
    reflect!(Tower { height: f64, inner: Inner, tags: Vec<u32>, children: Vec<Inner> });

    #[test]
    fn parses_fields_and_indices() {
        let p = Path::parse("children[2].x").unwrap();
        assert_eq!(
            p.segments(),
            [
                Segment::Field("children".into()),
                Segment::Index(2),
                Segment::Field("x".into())
            ]
        );
        assert_eq!(Path::parse("[0]").unwrap().segments(), [Segment::Index(0)]);
        assert_eq!(
            Path::parse("a").unwrap().segments(),
            [Segment::Field("a".into())]
        );
    }

    #[test]
    fn rejects_malformed_paths() {
        for bad in [
            "", ".", "a.", ".a", "a..b", "a[", "a[]", "a[x]", "a[1", "a]1[", "a b", "a[-1]",
        ] {
            assert!(Path::parse(bad).is_err(), "`{bad}` should be rejected");
        }
    }

    #[test]
    fn display_round_trips() {
        for s in ["a", "a.b", "a[1]", "children[2].x", "[3].y"] {
            assert_eq!(Path::parse(s).unwrap().to_string(), s);
        }
    }

    #[test]
    fn gets_nested_values() {
        let mut t = Tower {
            height: 3.0,
            tags: vec![7, 8],
            children: vec![Inner { x: 1.0 }, Inner { x: 2.5 }],
            ..Tower::default()
        };
        t.inner.x = 4.0;
        assert_eq!(get_path(&t, "height").unwrap(), Value::Float(3.0));
        assert_eq!(get_path(&t, "inner.x").unwrap(), Value::Float(4.0));
        assert_eq!(get_path(&t, "tags[1]").unwrap(), Value::UInt(8));
        assert_eq!(get_path(&t, "children[1].x").unwrap(), Value::Float(2.5));
    }

    #[test]
    fn sets_nested_values() {
        let mut t = Tower {
            tags: vec![1, 2],
            children: vec![Inner::default()],
            ..Tower::default()
        };
        set_path(&mut t, "height", &Value::Float(9.0)).unwrap();
        set_path(&mut t, "inner.x", &Value::Float(1.5)).unwrap();
        set_path(&mut t, "tags[0]", &Value::UInt(42)).unwrap();
        set_path(&mut t, "children[0].x", &Value::Int(3)).unwrap();
        assert!((t.height - 9.0).abs() < f64::EPSILON);
        assert!((t.inner.x - 1.5).abs() < f64::EPSILON);
        assert_eq!(t.tags, vec![42, 2]);
        assert!((t.children[0].x - 3.0).abs() < f64::EPSILON);
    }

    #[test]
    fn missing_targets_are_not_found_and_mismatches_are_invalid() {
        let mut t = Tower {
            tags: vec![1],
            ..Tower::default()
        };
        assert!(matches!(get_path(&t, "nope"), Err(AtlasError::NotFound(_))));
        assert!(matches!(
            get_path(&t, "tags[5]"),
            Err(AtlasError::NotFound(_))
        ));
        assert!(matches!(
            get_path(&t, "height.x"),
            Err(AtlasError::NotFound(_))
        ));
        assert!(matches!(
            set_path(&mut t, "tags[9]", &Value::UInt(1)),
            Err(AtlasError::NotFound(_))
        ));
        assert!(matches!(
            set_path(&mut t, "height", &Value::Str("x".into())),
            Err(AtlasError::InvalidArgument(_))
        ));
        assert!(
            t.height.abs() < f64::EPSILON,
            "a failed set leaves the value untouched"
        );
        assert!(matches!(
            get_path(&t, "a b"),
            Err(AtlasError::InvalidArgument(_))
        ));
    }
}
