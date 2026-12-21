//! Descriptions of reflected types: fields with their editor metadata, and enum variants.

use crate::Value;

/// What a save does with the values of a type (the `persist` marker of the save-games design):
/// `reflect!(Name: Persisted { .. })`, `reflect!(Name: Derived { .. })`, or
/// `const PERSISTENCE` in a hand-written `Describe`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Persistence {
    /// Not marked: a save keeps it, so no game state is lost by a forgotten marker; the engine's
    /// own components are all marked (a test of `atlas-scene` checks it).
    #[default]
    Unclassified,
    /// Kept by a save.
    Persisted,
    /// Rebuilt after a load from the persisted data (a cache, an index, a world matrix).
    Derived,
}

impl Persistence {
    /// Whether a save keeps values of this kind.
    #[must_use]
    pub fn is_saved(self) -> bool {
        self != Self::Derived
    }
}

/// The range of values a numeric field is meant to take (editor metadata: `apply` does not
/// enforce it).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FieldRange {
    /// Lowest value.
    pub min: f64,
    /// Highest value.
    pub max: f64,
}

/// Field of a reflected type.
///
/// `name` and `type_name` are the field as written; the rest is metadata the derive takes from
/// attributes (`#[reflect(default = .., range = a..=b, step = s, unit = "..", hidden, advanced)]`)
/// and doc comments; the hand-written `reflect!` takes range, step, unit and default after the
/// type (`f32 [range(0.0, 1.0), step(0.01), unit("m"), default(0.5)]`) and leaves the rest empty.
#[derive(Clone, Debug, PartialEq)]
pub struct FieldInfo {
    /// Name of the field (`"0"`, `"1"`, .. in a tuple variant).
    pub name: &'static str,
    /// Name of the field's type as written.
    pub type_name: &'static str,
    /// Doc comment of the field, one line per comment line.
    pub doc: Option<&'static str>,
    /// Value the editor resets the field to.
    pub default: Option<Value>,
    /// Range of a numeric field.
    pub range: Option<FieldRange>,
    /// The change of one editor step (a pixel of a drag, an arrow press) of a numeric field.
    pub step: Option<f64>,
    /// Unit of the value (`"m"`, `"kg"`, `"s"`).
    pub unit: Option<&'static str>,
    /// Not shown in the inspector.
    pub hidden: bool,
    /// Shown only in the inspector's advanced section.
    pub advanced: bool,
}

impl FieldInfo {
    /// A field with a name and a type and no metadata.
    #[must_use]
    pub const fn new(name: &'static str, type_name: &'static str) -> Self {
        Self {
            name,
            type_name,
            doc: None,
            default: None,
            range: None,
            step: None,
            unit: None,
            hidden: false,
            advanced: false,
        }
    }

    /// This field with the range `min..=max`.
    #[must_use]
    pub const fn range(mut self, min: f64, max: f64) -> Self {
        self.range = Some(FieldRange { min, max });
        self
    }

    /// This field with an editor step of `step`.
    #[must_use]
    pub const fn step(mut self, step: f64) -> Self {
        self.step = Some(step);
        self
    }

    /// This field with the unit `unit`.
    #[must_use]
    pub const fn unit(mut self, unit: &'static str) -> Self {
        self.unit = Some(unit);
        self
    }

    /// This field with the value the editor resets it to (`hp: i32 [default(100)]` in
    /// `reflect!`).
    #[must_use]
    #[expect(
        clippy::needless_pass_by_value,
        reason = "`reflect!` writes the default as a literal after the field's type"
    )]
    pub fn default<T: crate::Reflect>(mut self, value: T) -> Self {
        self.default = Some(value.to_value());
        self
    }

    /// The value the editor resets the field to: its declared `default`, else the default of a
    /// scalar type (zero, `false`, empty text); none for any other type without a declared one.
    #[must_use]
    pub fn reset_value(&self) -> Option<Value> {
        reset_value(self.type_name, self.default.as_ref())
    }

    /// Whether `value` is of the field's kind: a number for a float, a whole number (not
    /// negative for an unsigned type) for an integer, a flag for `bool`, text for `String`;
    /// any value for another type (its own reader checks it).
    #[must_use]
    pub fn takes(&self, value: &Value) -> bool {
        takes(self.type_name, value)
    }
}

/// [`FieldInfo::reset_value`] over a type name.
fn reset_value(type_name: &str, default: Option<&Value>) -> Option<Value> {
    if let Some(v) = default {
        return Some(v.clone());
    }
    match type_name {
        "f32" | "f64" => Some(Value::Float(0.0)),
        "i8" | "i16" | "i32" | "i64" | "isize" => Some(Value::Int(0)),
        "u8" | "u16" | "u32" | "u64" | "usize" => Some(Value::UInt(0)),
        "bool" => Some(Value::Bool(false)),
        "String" => Some(Value::Str(String::new())),
        _ => None,
    }
}

/// [`FieldInfo::takes`] over a type name.
fn takes(type_name: &str, value: &Value) -> bool {
    match type_name {
        "f32" | "f64" => matches!(value, Value::Float(_) | Value::Int(_) | Value::UInt(_)),
        "i8" | "i16" | "i32" | "i64" | "isize" => matches!(value, Value::Int(_) | Value::UInt(_)),
        "u8" | "u16" | "u32" | "u64" | "usize" => {
            matches!(value, Value::UInt(_)) || matches!(value, Value::Int(n) if *n >= 0)
        }
        "bool" => matches!(value, Value::Bool(_)),
        "String" => matches!(value, Value::Str(_)),
        _ => true,
    }
}

/// An owned description of a field, for fields read at run time (an exported script variable)
/// rather than known at compile time: [`FieldInfo`] with owned names, plus the inspector
/// group and the names the field had before (`was`). The script hosts produce it; the
/// inspector reads one shape for a reflected component and a script component.
///
/// `type_name` uses the Rust names of [`FieldInfo`] (`f32`, `i32`, `u64`, `bool`, ..), so the
/// reset and kind rules are the same for both.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FieldSchema {
    /// Name of the field.
    pub name: String,
    /// Name of the field's type, as [`FieldInfo::type_name`] writes it.
    pub type_name: String,
    /// Doc text, one line per comment line (the inspector's tooltip).
    pub doc: Option<String>,
    /// Value the field starts with and the editor resets it to.
    pub default: Option<Value>,
    /// Range of a numeric field.
    pub range: Option<FieldRange>,
    /// The change of one editor step of a numeric field.
    pub step: Option<f64>,
    /// Unit of the value.
    pub unit: Option<String>,
    /// The inspector group the field is shown under.
    pub group: Option<String>,
    /// Not shown in the inspector.
    pub hidden: bool,
    /// Shown only in the inspector's advanced section.
    pub advanced: bool,
    /// Earlier names of the field, oldest last as written: a stored value under one of them
    /// is kept.
    pub was: Vec<String>,
}

impl FieldSchema {
    /// A field with a name and a type and no metadata.
    #[must_use]
    pub fn new(name: &str, type_name: &str) -> Self {
        Self {
            name: name.to_owned(),
            type_name: type_name.to_owned(),
            ..Self::default()
        }
    }

    /// The value the editor resets the field to (the rule of [`FieldInfo::reset_value`]).
    #[must_use]
    pub fn reset_value(&self) -> Option<Value> {
        reset_value(&self.type_name, self.default.as_ref())
    }

    /// Whether `value` is of the field's kind (the rule of [`FieldInfo::takes`]).
    #[must_use]
    pub fn takes(&self, value: &Value) -> bool {
        takes(&self.type_name, value)
    }
}

impl From<&FieldInfo> for FieldSchema {
    fn from(info: &FieldInfo) -> Self {
        Self {
            name: info.name.to_owned(),
            type_name: info.type_name.to_owned(),
            doc: info.doc.map(str::to_owned),
            default: info.default.clone(),
            range: info.range,
            step: info.step,
            unit: info.unit.map(str::to_owned),
            group: None,
            hidden: info.hidden,
            advanced: info.advanced,
            was: Vec::new(),
        }
    }
}

/// The shape of an enum variant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VariantKind {
    /// No data: the value is the variant name as text.
    Unit,
    /// Unnamed fields: the value is `{ Variant: [..] }`.
    Tuple,
    /// Named fields: the value is `{ Variant: { field: .. } }`.
    Struct,
}

/// Variant of a reflected enum.
#[derive(Clone, Debug, PartialEq)]
pub struct VariantInfo {
    /// Name of the variant.
    pub name: &'static str,
    /// Doc comment of the variant.
    pub doc: Option<&'static str>,
    /// Shape of the variant.
    pub kind: VariantKind,
    /// Fields in declaration order (named `"0"`, `"1"`, .. for a tuple variant).
    pub fields: Vec<FieldInfo>,
}

/// Description of a reflected type.
#[derive(Clone, Debug, PartialEq)]
pub struct TypeInfo {
    /// Name of the type.
    pub name: &'static str,
    /// Doc comment of the type.
    pub doc: Option<&'static str>,
    /// Fields of a struct in declaration order (empty for an enum).
    pub fields: Vec<FieldInfo>,
    /// Variants of an enum in declaration order (empty for a struct).
    pub variants: Vec<VariantInfo>,
}

impl TypeInfo {
    /// A struct description with no doc text.
    #[must_use]
    pub fn new(name: &'static str, fields: Vec<FieldInfo>) -> Self {
        Self {
            name,
            doc: None,
            fields,
            variants: Vec::new(),
        }
    }
}
