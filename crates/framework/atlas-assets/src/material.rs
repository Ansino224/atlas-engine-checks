//! The `material_type` and `material` documents (shader-system SH-4, feature `materials`): the
//! parameters and texture slots a surface declares, as a [`MaterialType`] of `atlas-shader`, and
//! the values of one material of a type.
//!
//! ```text
//! //! atlas material_type 1
//! {
//!   id: "mt_rock00001", template: "project::rock",      // shaders/rock.wgsl
//!   params: [ { id: "p_tint", name: "tint", kind: "color", default: [0.5, 0.5, 0.5] },
//!             { id: "p_moss", name: "moss", kind: "f32", range: [0, 1], default: 0.3 } ],
//!   textures: [ { id: "t_base", name: "base_map", role: "base_color" } ],
//!   options: [ { id: "o_moss", name: "moss", kind: "bool" },       // the surface's `@if(moss)`
//!              { id: "o_detail", name: "detail", kind: "enum", values: ["low", "high"] } ],
//! }
//!
//! //! atlas material 1
//! {
//!   type: "materials/rock.material-type.atl",             // or "standard", the engine's own
//!   params: { p_moss: 0.6 },
//!   textures: { t_base: "textures/rock.png" },
//!   options: { o_moss: true, o_detail: "high" },
//! }
//! ```
//!
//! A material says its values by id, so a parameter may change its name; what it leaves out is
//! the default of the type. Colours are written as sRGB, the way a picture editor shows them, and
//! come out linear. An option (SH-5) is a feature of the surface that a material turns on; the
//! rest of its keys are in `docs/modules/atlas-shader.md`. Every refusal names the file and the field: `ATL-MATERIAL-0001` for a
//! document that is not valid, `0002` for a name that cannot be used, `0003` for a value that does
//! not fit its parameter, and `ATL-SHADER-0012` for an option whose feature the project leaves
//! out.

use atlas_core::Result;
use atlas_format::{parse, Limits};
use atlas_math::det;
use atlas_reflect::Value;
use atlas_shader::{
    bad_material_reference, bad_material_value, invalid_material, stripped_option, MaterialType,
    OptionKind, OptionMode, Param, ParamKind, ShaderOption, TextureRole, TextureSlot, DEFAULT_MODE,
};

use crate::ProjectPath;

/// The document type of a material type in the header.
pub const MATERIAL_TYPE_TYPE: &str = "material_type"; // fixed: the format name of formats.toml
/// The version this build reads.
pub const MATERIAL_TYPE_VERSION: u32 = 1; // fixed: the schema version of the material_type document
/// The document type of a material in the header.
pub const MATERIAL_TYPE: &str = "material"; // fixed: the format name of formats.toml
/// The version this build reads.
pub const MATERIAL_VERSION: u32 = 1; // fixed: the schema version of the material document
/// What a material names the engine's own type by.
pub const STANDARD: &str = "standard"; // fixed: the name of the engine's type
/// The largest document read: a type with every parameter and slot takes a fifth of it.
const MAX_BYTES: usize = 64 << 10; // fixed: refuse more before parsing

const TYPE_KEYS: [&str; 6] = ["id", "kind", "template", "params", "textures", "options"]; // fixed: the format
const PARAM_KEYS: [&str; 5] = ["id", "name", "kind", "range", "default"]; // fixed: the format
const SLOT_KEYS: [&str; 3] = ["id", "name", "role"]; // fixed: the format
const OPTION_KEYS: [&str; 11] = [
    "id", "name", "kind", "values", "range", "default", "rank", "cost", "mode", "pinned", "feature",
]; // fixed: the format
const MATERIAL_KEYS: [&str; 5] = ["id", "type", "params", "textures", "options"]; // fixed: the format
/// The kinds of a parameter by name; `color` is a `vec4` written as sRGB.
const KINDS: [(&str, ParamKind); 8] = [
    ("f32", ParamKind::F32),
    ("i32", ParamKind::I32),
    ("u32", ParamKind::U32),
    ("bool", ParamKind::Bool),
    ("vec2", ParamKind::Vec2),
    ("vec3", ParamKind::Vec3),
    ("vec4", ParamKind::Vec4),
    ("color", ParamKind::Vec4),
]; // fixed: the format

type Fields = [(String, Value)];

/// The fields of the document `text`, checked to be a `doc_type` of `version`.
fn document(
    file: &str,
    text: &str,
    (doc_type, version): (&str, u32),
) -> Result<Vec<(String, Value)>> {
    let limits = Limits {
        max_bytes: MAX_BYTES,
        ..Limits::default()
    };
    let document = parse(file, text, &limits)
        .map_err(|e| invalid_material(file, "the text", &e.to_string()))?;
    let found = &document.header.doc_type;
    if found != doc_type {
        let reason = format!("the document type is `{found}`, not `{doc_type}`");
        return Err(invalid_material(file, "the header", &reason));
    }
    document
        .expect_version(file, version)
        .map_err(|e| invalid_material(file, "the header", &e.to_string()))?;
    match document.value {
        Value::Struct(fields) => Ok(fields),
        _ => Err(invalid_material(
            file,
            "the document",
            "it must be a struct `{ .. }`",
        )),
    }
}

fn get<'a>(fields: &'a Fields, key: &str) -> Option<&'a Value> {
    fields.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

/// One struct of a document: its fields and the path that names it in an error (`params[2].`).
#[derive(Clone, Copy)]
struct At<'a> {
    file: &'a str,
    path: &'a str,
    fields: &'a Fields,
}

impl<'a> At<'a> {
    /// Refuses a key that is not one of `keys`.
    fn only(self, keys: &[&str]) -> Result<()> {
        match self.fields.iter().find(|(k, _)| !keys.contains(&&**k)) {
            None => Ok(()),
            Some((key, _)) => {
                let reason = format!("it is not a key; the keys are: {}", keys.join(", "));
                Err(self.refuse(key, &reason))
            }
        }
    }

    fn refuse(self, key: &str, reason: &str) -> atlas_core::AtlasError {
        invalid_material(self.file, &format!("{}{key}", self.path), reason)
    }

    /// The text at `key`, `None` without it.
    fn text(self, key: &str) -> Result<Option<&'a str>> {
        match get(self.fields, key) {
            None => Ok(None),
            Some(Value::Str(text)) => Ok(Some(text)),
            Some(_) => Err(self.refuse(key, "it must be a string")),
        }
    }

    /// The text at `key`, which must be there and not empty.
    fn named(self, key: &str) -> Result<&'a str> {
        self.text(key)?
            .filter(|text| !text.is_empty())
            .ok_or_else(|| self.refuse(key, "it must be there and not empty"))
    }

    /// The whole number at `key`, 0 without it.
    fn whole(self, key: &str) -> Result<u32> {
        match get(self.fields, key) {
            None => Ok(0),
            Some(value) => {
                whole(value).ok_or_else(|| self.refuse(key, "it must be a whole number, 0 or more"))
            }
        }
    }

    /// The flag at `key`, off without it.
    fn flag(self, key: &str) -> Result<bool> {
        match get(self.fields, key) {
            None => Ok(false),
            Some(Value::Bool(on)) => Ok(*on),
            Some(_) => Err(self.refuse(key, "it must be `true` or `false`")),
        }
    }
}

/// The structs of the list `key`, each with its path; nothing without the key.
fn each<'a, T>(
    file: &str,
    fields: &'a Fields,
    key: &str,
    read: impl Fn(At<'_>) -> Result<T>,
) -> Result<Vec<T>> {
    let items: &'a [Value] = match get(fields, key) {
        None => &[],
        Some(Value::List(items)) => items,
        Some(_) => return Err(invalid_material(file, key, "it must be a list")),
    };
    items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let Value::Struct(fields) = item else {
                let reason = "it must be a struct `{ .. }`";
                return Err(invalid_material(file, &format!("{key}[{index}]"), reason));
            };
            let path = format!("{key}[{index}].");
            read(At {
                file,
                path: &path,
                fields,
            })
        })
        .collect()
}

/// The value as a number, when it is one.
fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Float(f) => Some(*f),
        Value::Int(i) => Some(*i as f64),
        Value::UInt(u) => Some(*u as f64),
        _ => None,
    }
}

/// The value as a whole number, when it is one.
fn whole(value: &Value) -> Option<u32> {
    match value {
        Value::Int(i) => u32::try_from(*i).ok(),
        Value::UInt(u) => u32::try_from(*u).ok(),
        _ => None,
    }
}

/// The light of an sRGB channel (above 1 too, for a colour that gives off light).
fn linear(c: f64) -> f64 {
    if c <= 0.040_45 {
        c / 12.92
    } else {
        det::powf((c + 0.055) / 1.055, 2.4)
    }
}

/// `value` as a value of `param`, or why it does not fit.
fn value_of(param: &Param, value: &Value) -> std::result::Result<[f64; 4], String> {
    let mut out = [0.0, 0.0, 0.0, if param.colour { 1.0 } else { 0.0 }];
    if param.kind == ParamKind::Bool {
        let Value::Bool(on) = value else {
            return Err("it must be `true` or `false`".into());
        };
        out[0] = f64::from(u8::from(*on));
        return Ok(out);
    }
    let count = param.kind.numbers();
    let single = std::slice::from_ref(value);
    let items = match value {
        Value::List(items) if count > 1 => items,
        _ if count == 1 => single,
        _ => return Err(format!("it must be a list of {count} numbers")),
    };
    if items.len() != count && !(param.colour && items.len() == 3) {
        return Err(format!("it has {} numbers, not {count}", items.len()));
    }
    for (place, item) in out.iter_mut().zip(items) {
        let n = number(item).ok_or("it must be a number")?;
        let [min, max] = param.range.unwrap_or(match param.kind {
            _ if param.colour => [0.0, 1.0],
            ParamKind::I32 => [f64::from(i32::MIN), f64::from(i32::MAX)],
            ParamKind::U32 => [0.0, f64::from(u32::MAX)],
            _ => [f64::from(f32::MIN), f64::from(f32::MAX)],
        });
        if !(min..=max).contains(&n) {
            return Err(format!("{n} is not from {min} to {max}"));
        }
        if matches!(param.kind, ParamKind::I32 | ParamKind::U32) && n.fract().abs() > 0.0 {
            return Err(format!("{n} is not a whole number"));
        }
        *place = n;
    }
    if param.colour {
        for channel in &mut out[..3] {
            *channel = linear(*channel);
        }
    }
    Ok(out)
}

/// The limits of a parameter, if it says them.
fn range(at: At<'_>, kind: ParamKind) -> Result<Option<[f64; 2]>> {
    let Some(value) = get(at.fields, "range") else {
        return Ok(None);
    };
    if kind == ParamKind::Bool {
        return Err(at.refuse("range", "a `bool` has none"));
    }
    let Value::List(items) = value else {
        return Err(at.refuse("range", "it must be `[least, most]`"));
    };
    // Inside what the kind can hold, so the bytes of a value are the value.
    let holds = match kind {
        ParamKind::I32 => [f64::from(i32::MIN), f64::from(i32::MAX)],
        ParamKind::U32 => [0.0, f64::from(u32::MAX)],
        _ => [f64::from(f32::MIN), f64::from(f32::MAX)],
    };
    match items
        .iter()
        .map(number)
        .collect::<Option<Vec<_>>>()
        .as_deref()
    {
        Some(&[min, max]) if min <= max && holds[0] <= min && max <= holds[1] => {
            Ok(Some([min, max]))
        }
        _ => Err(at.refuse(
            "range",
            "it must be `[least, most]`, numbers the kind can hold",
        )),
    }
}

fn param(at: At<'_>) -> Result<Param> {
    at.only(&PARAM_KEYS)?;
    let (id, name, kind_name) = (at.named("id")?, at.named("name")?, at.named("kind")?);
    let Some((_, kind)) = KINDS.iter().find(|(known, _)| *known == kind_name) else {
        let names = KINDS.map(|(known, _)| known).join(", ");
        return Err(at.refuse("kind", &format!("it is one of: {names}")));
    };
    let mut param = Param {
        id: id.to_owned(),
        name: name.to_owned(),
        kind: *kind,
        colour: kind_name == "color",
        default: [0.0; 4],
        range: range(at, *kind)?,
    };
    let zero = match (kind, kind.numbers()) {
        (ParamKind::Bool, _) => Value::Bool(false),
        (_, 1) => Value::Int(0),
        (_, n) => Value::List(vec![Value::Int(0); n]),
    };
    let default = get(at.fields, "default").unwrap_or(&zero);
    param.default = value_of(&param, default)
        .map_err(|reason| bad_material_value(at.file, &format!("{}default", at.path), &reason))?;
    Ok(param)
}

fn slot(at: At<'_>) -> Result<TextureSlot> {
    at.only(&SLOT_KEYS)?;
    let (id, name, role_name) = (at.named("id")?, at.named("name")?, at.named("role")?);
    let known = TextureRole::NAMES
        .iter()
        .find(|(known, _)| *known == role_name);
    let Some((_, role)) = known else {
        let names = TextureRole::NAMES.map(|(known, _)| known).join(", ");
        return Err(at.refuse("role", &format!("it is one of: {names}")));
    };
    Ok(TextureSlot {
        id: id.to_owned(),
        name: name.to_owned(),
        role: *role,
    })
}

/// The choice of `kind` that `value` writes, or why it is none.
fn choice_of(kind: &OptionKind, value: &Value) -> std::result::Result<u32, String> {
    let said = match (kind, value) {
        (OptionKind::Bool, Value::Bool(on)) => Some(on.to_string()),
        (OptionKind::Enum(_), Value::Str(name)) => Some(name.clone()),
        (OptionKind::Range { .. }, value) => whole(value).map(|n| n.to_string()),
        _ => None,
    };
    said.and_then(|said| kind.choice(&said))
        .ok_or_else(|| match kind {
            OptionKind::Bool => "it must be `true` or `false`".to_owned(),
            OptionKind::Enum(names) => format!("it must be one of: {}", names.join(", ")),
            OptionKind::Range { min, max } => {
                format!("it must be a whole number from {min} to {max}")
            }
        })
}

/// What an option chooses among: `values` belongs to an `enum`, `range` to a `range`.
fn option_kind(at: At<'_>) -> Result<OptionKind> {
    let name = at.named("kind")?;
    let other = match name {
        "bool" => vec!["values", "range"],
        "enum" => vec!["range"],
        "range" => vec!["values"],
        _ => return Err(at.refuse("kind", "it is one of: bool, enum, range")),
    };
    if let Some(key) = other.into_iter().find(|key| get(at.fields, key).is_some()) {
        return Err(at.refuse(key, &format!("an option of kind `{name}` has none")));
    }
    let list = |key: &str| match get(at.fields, key) {
        Some(Value::List(items)) => items.as_slice(),
        _ => &[],
    };
    match name {
        "bool" => Ok(OptionKind::Bool),
        "enum" => {
            let text = |value: &Value| match value {
                Value::Str(name) => Some(name.clone()),
                _ => None,
            };
            let names: Option<Vec<_>> = list("values").iter().map(text).collect();
            let names = names.filter(|names| !names.is_empty());
            let missing = || at.refuse("values", "it must be a list of names");
            Ok(OptionKind::Enum(names.ok_or_else(missing)?))
        }
        _ => match list("range") {
            [min, max] => whole(min).zip(whole(max)),
            _ => None,
        }
        .map(|(min, max)| OptionKind::Range { min, max })
        .ok_or_else(|| at.refuse("range", "it must be `[least, most]`, whole numbers")),
    }
}

fn option(at: At<'_>) -> Result<ShaderOption> {
    at.only(&OPTION_KEYS)?;
    let kind = option_kind(at)?;
    let default = match get(at.fields, "default") {
        None => 0,
        Some(value) => choice_of(&kind, value).map_err(|reason| {
            bad_material_value(at.file, &format!("{}default", at.path), &reason)
        })?,
    };
    let mode = match at.text("mode")? {
        None => DEFAULT_MODE,
        Some(name) => {
            let known = OptionMode::NAMES.iter().find(|(known, _)| *known == name);
            let names = OptionMode::NAMES.map(|(known, _)| known).join(", ");
            let refuse = || at.refuse("mode", &format!("it is one of: {names}"));
            known.ok_or_else(refuse)?.1
        }
    };
    Ok(ShaderOption {
        id: at.named("id")?.to_owned(),
        name: at.named("name")?.to_owned(),
        kind,
        default,
        rank: at.whole("rank")?,
        cost: at.whole("cost")?,
        mode,
        pinned: at.flag("pinned")?,
        feature: at.text("feature")?.map(str::to_owned),
    })
}

/// Whether `name` is a module of a project: `project::` and the path of its file under
/// `shaders/`, with `::` for `/`.
fn is_project_module(name: &str) -> bool {
    let word = |part: &str| {
        !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    };
    name.strip_prefix("project::")
        .is_some_and(|rest| rest.split("::").all(word))
}

/// Reads and checks a `material_type` document.
///
/// # Errors
/// `ATL-MATERIAL-0001` with `file` and the field for text that does not parse, a document of
/// another type or version, a key that is not one (the passes and render state of the design are
/// not built), and what [`MaterialType::new`] and [`MaterialType::with_options`] refuse;
/// `ATL-MATERIAL-0002` for a template that is not a module of the project; `ATL-MATERIAL-0003`
/// for a default that does not fit its kind or range.
pub fn material_type_of(file: &str, text: &str) -> Result<MaterialType> {
    let fields = document(file, text, (MATERIAL_TYPE_TYPE, MATERIAL_TYPE_VERSION))?;
    let at = At {
        file,
        path: "",
        fields: &fields,
    };
    at.only(&TYPE_KEYS)?;
    at.text("id")?;
    if at.text("kind")?.is_some_and(|kind| kind != "surface") {
        return Err(at.refuse("kind", "it is `surface`, the one kind there is"));
    }
    let template = at.named("template")?;
    if !is_project_module(template) {
        let reason = format!(
            "`{template}` is not a module of the project; `shaders/rock.wgsl` is `project::rock`"
        );
        return Err(bad_material_reference(file, "template", &reason));
    }
    let params = each(file, &fields, "params", param)?;
    let textures = each(file, &fields, "textures", slot)?;
    let options = each(file, &fields, "options", option)?;
    MaterialType::new(file, template, params, textures)?.with_options(options)
}

/// A `material` document: the type it names and what it says, not yet held against the type.
#[derive(Clone, Debug, PartialEq)]
pub struct MaterialDocument {
    file: String,
    type_name: String,
    params: Vec<(String, Value)>,
    textures: Vec<(String, Value)>,
    options: Vec<(String, Value)>,
}

/// The values of a material, one per parameter and one per slot of its type.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MaterialValues {
    /// The values, colours linear; a kind of fewer than four numbers uses the first.
    pub params: Vec<[f64; 4]>,
    /// The project path of the picture in each slot.
    pub textures: Vec<Option<String>>,
    /// The choices of its options ([`MaterialType::option_bits`]).
    pub options: u32,
}

/// The members of the struct at `key`; nothing without it.
fn members(at: At<'_>, key: &str) -> Result<Vec<(String, Value)>> {
    match get(at.fields, key) {
        None => Ok(Vec::new()),
        Some(Value::Struct(members)) => Ok(members.clone()),
        Some(_) => Err(at.refuse(key, "it must be a struct `{ id: value }`")),
    }
}

/// Reads a `material` document. Its values are checked by [`MaterialDocument::resolve`], which
/// needs the type.
///
/// # Errors
/// `ATL-MATERIAL-0001` with `file` and the field, as [`material_type_of`].
pub fn material_of(file: &str, text: &str) -> Result<MaterialDocument> {
    let fields = document(file, text, (MATERIAL_TYPE, MATERIAL_VERSION))?;
    let at = At {
        file,
        path: "",
        fields: &fields,
    };
    at.only(&MATERIAL_KEYS)?;
    at.text("id")?;
    Ok(MaterialDocument {
        file: file.to_owned(),
        type_name: at.named("type")?.to_owned(),
        params: members(at, "params")?,
        textures: members(at, "textures")?,
        options: members(at, "options")?,
    })
}

impl MaterialDocument {
    /// The project path of its type, or [`STANDARD`].
    #[must_use]
    pub fn type_name(&self) -> &str {
        &self.type_name
    }

    /// Its values held against `ty`, with the defaults of what it does not say.
    ///
    /// # Errors
    /// `ATL-MATERIAL-0001` for an id that `ty` does not declare; `ATL-MATERIAL-0002` for a
    /// picture whose name is not a path in the project; `ATL-MATERIAL-0003` for a value of
    /// another kind or out of its range; `ATL-SHADER-0012` for an option turned on that the
    /// project of `ty` leaves out ([`MaterialType::stripped`]).
    pub fn resolve(&self, ty: &MaterialType) -> Result<MaterialValues> {
        let mut values = MaterialValues {
            params: ty.params().iter().map(|p| p.default).collect(),
            textures: vec![None; ty.textures().len()],
            options: self.choices(ty)?,
        };
        for (id, value) in &self.params {
            let field = format!("params.{id}");
            let found = ty.params().iter().zip(&mut values.params);
            let Some((param, place)) = found.into_iter().find(|(p, _)| p.id == *id) else {
                let ids = ty.params().iter().map(|p| p.id.as_str());
                return Err(self.unknown(ty, &field, ids));
            };
            *place = value_of(param, value)
                .map_err(|reason| bad_material_value(&self.file, &field, &reason))?;
        }
        for (id, value) in &self.textures {
            let field = format!("textures.{id}");
            let mut found = ty.textures().iter().zip(&mut values.textures);
            let Some((_, place)) = found.find(|(t, _)| t.id == *id) else {
                let ids = ty.textures().iter().map(|t| t.id.as_str());
                return Err(self.unknown(ty, &field, ids));
            };
            let Value::Str(path) = value else {
                let reason = "it must be a string, the path of a picture";
                return Err(bad_material_value(&self.file, &field, reason));
            };
            if !path.is_empty() {
                ProjectPath::new(path)
                    .map_err(|e| bad_material_reference(&self.file, &field, &e.to_string()))?;
                *place = Some(path.clone());
            }
        }
        Ok(values)
    }

    /// The word of the options it says, held against those of `ty`.
    fn choices(&self, ty: &MaterialType) -> Result<u32> {
        let mut choices: Vec<u32> = ty.options().iter().map(|o| o.default).collect();
        for (id, value) in &self.options {
            let field = format!("options.{id}");
            let choice = |option: &ShaderOption| {
                choice_of(&option.kind, value)
                    .map_err(|reason| bad_material_value(&self.file, &field, &reason))
            };
            let mut found = ty.options().iter().zip(&mut choices);
            if let Some((option, place)) = found.find(|(o, _)| o.id == *id) {
                *place = choice(option)?;
                continue;
            }
            let Some(option) = ty.left_out().iter().find(|o| o.id == *id) else {
                let ids = ty.options().iter().map(|o| o.id.as_str());
                return Err(self.unknown(ty, &field, ids));
            };
            if choice(option)? != option.off() {
                let feature = option.feature.as_deref().unwrap_or_default();
                return Err(stripped_option(&self.file, id, feature));
            }
        }
        Ok(ty.option_bits(&choices))
    }

    /// The error of an id that `ty` does not declare.
    fn unknown<'a>(
        &self,
        ty: &MaterialType,
        field: &str,
        ids: impl Iterator<Item = &'a str>,
    ) -> atlas_core::AtlasError {
        let ids: Vec<&str> = ids.collect();
        let reason = format!(
            "the type `{}` has no such id; it has: {}",
            ty.file(),
            ids.join(", ")
        );
        invalid_material(&self.file, field, &reason)
    }
}

#[cfg(test)]
#[path = "material_tests.rs"]
mod tests;
