//! The `physics_material` document (PX-2, feature `physics`): the surface of the colliders that
//! name it, as a [`Material`] of `atlas-physics`.
//!
//! ```text
//! //! atlas physics_material 1
//! {
//!   friction: 0.02, restitution: 0.1, density: 917.0,
//!   friction_combine: "min", restitution_combine: "average",
//! }
//! ```
//!
//! Every key may be left out for the default of `Material` (0.5, 0, 1000, `average`,
//! `average`); `id` is the optional asset id of every document. Every refusal, text that does
//! not parse included, is `ATL-PHYS-0015` with the file and the field.

use atlas_core::{err, AtlasError, Result};
use atlas_format::{parse, Limits};
use atlas_math::Real;
use atlas_physics::errors::BAD_MATERIAL;
use atlas_physics::{CombineRule, Material};
use atlas_reflect::Value;

/// The document type in the header.
pub const PHYSICS_MATERIAL_TYPE: &str = "physics_material"; // fixed: the format name of formats.toml
/// The version this build reads.
pub const PHYSICS_MATERIAL_VERSION: u32 = 1; // fixed: the schema version of the physics_material document
/// The largest document read: a whole one takes a tenth of it.
const MAX_BYTES: usize = 4 << 10; // fixed: refuse more before parsing

const KEYS: [&str; 6] = [
    "id",
    "friction",
    "restitution",
    "density",
    "friction_combine",
    "restitution_combine",
]; // fixed: the format
/// The combine rules by name, in the order of `CombineRule` (the later wins).
const RULES: [(&str, CombineRule); 4] = [
    ("average", CombineRule::Average),
    ("min", CombineRule::Min),
    ("multiply", CombineRule::Multiply),
    ("max", CombineRule::Max),
]; // fixed: the rules of atlas-physics, design section 5.2

/// `ATL-PHYS-0015`: the physics material `path` cannot be used, at `field`, for `reason`.
#[must_use]
pub fn bad_physics_material(path: &str, field: &str, reason: &str) -> AtlasError {
    err!(BAD_MATERIAL, path = path, field = field, reason = reason)
}

/// The number at `key` of `fields`, `default` without it, refused outside `min..=max`.
fn number(
    file: &str,
    fields: &[(String, Value)],
    key: &str,
    default: Real,
    [min, max]: [f64; 2],
) -> Result<Real> {
    let value = match fields.iter().find(|(k, _)| k == key).map(|(_, v)| v) {
        None => return Ok(default),
        Some(Value::Float(f)) => *f,
        Some(Value::Int(i)) => *i as f64,
        Some(Value::UInt(u)) => *u as f64,
        Some(_) => return Err(bad_physics_material(file, key, "it must be a number")),
    };
    if (min..=max).contains(&value) {
        Ok(value as Real)
    } else {
        let reason = format!("it must be from {min} to {max}");
        Err(bad_physics_material(file, key, &reason))
    }
}

/// The combine rule at `key` of `fields`, `average` without it.
fn rule(file: &str, fields: &[(String, Value)], key: &str) -> Result<CombineRule> {
    match fields.iter().find(|(k, _)| k == key).map(|(_, v)| v) {
        None => Ok(CombineRule::default()),
        Some(Value::Str(name)) => RULES
            .iter()
            .find(|(known, _)| known == name)
            .map(|(_, rule)| *rule)
            .ok_or_else(|| {
                bad_physics_material(file, key, "it is one of: average, min, multiply, max")
            }),
        Some(_) => Err(bad_physics_material(file, key, "it must be a string")),
    }
}

/// Reads and checks a `physics_material` document.
///
/// # Errors
/// `ATL-PHYS-0015` with `file` and the field for text that does not parse, a document of
/// another type or version, an unknown key, or a value of the wrong kind or out of its range
/// (friction 0 to 10, restitution 0 to 1, density 0.01 to 100 000).
pub fn physics_material_of(file: &str, text: &str) -> Result<Material> {
    let limits = Limits {
        max_bytes: MAX_BYTES,
        ..Limits::default()
    };
    let document = parse(file, text, &limits)
        .map_err(|e| bad_physics_material(file, "the text", &e.to_string()))?;
    if document.header.doc_type != PHYSICS_MATERIAL_TYPE {
        let reason = format!(
            "the document type is `{}`, not `{PHYSICS_MATERIAL_TYPE}`",
            document.header.doc_type
        );
        return Err(bad_physics_material(file, "the header", &reason));
    }
    document
        .expect_version(file, PHYSICS_MATERIAL_VERSION)
        .map_err(|e| bad_physics_material(file, "the header", &e.to_string()))?;
    let Value::Struct(fields) = &document.value else {
        return Err(bad_physics_material(
            file,
            "the document",
            "it must be a struct `{ .. }`",
        ));
    };
    if let Some((key, _)) = fields.iter().find(|(k, _)| !KEYS.contains(&k.as_str())) {
        let reason = format!("it is not a key; the keys are: {}", KEYS.join(", "));
        return Err(bad_physics_material(file, key, &reason));
    }
    if fields
        .iter()
        .any(|(k, v)| k == "id" && !matches!(v, Value::Str(_)))
    {
        return Err(bad_physics_material(file, "id", "it must be a string"));
    }
    let whole = Material::default();
    Ok(Material {
        friction: number(file, fields, "friction", whole.friction, [0.0, 10.0])?,
        restitution: number(file, fields, "restitution", whole.restitution, [0.0, 1.0])?,
        density: number(file, fields, "density", whole.density, [0.01, 1.0e5])?,
        friction_combine: rule(file, fields, "friction_combine")?,
        restitution_combine: rule(file, fields, "restitution_combine")?,
    })
}

/// The name of a combine rule in the document.
fn rule_name(rule: CombineRule) -> &'static str {
    RULES
        .iter()
        .find(|(_, known)| *known == rule)
        .map_or("average", |(name, _)| name)
}

/// The text of a `physics_material` document holding `material`, every key written; what
/// [`physics_material_of`] reads back to the same material.
#[must_use]
pub fn physics_material_text(material: &Material) -> String {
    format!(
        "//! atlas {PHYSICS_MATERIAL_TYPE} {PHYSICS_MATERIAL_VERSION}\n{{\n  friction: {:?},\n  \
         restitution: {:?},\n  density: {:?},\n  friction_combine: \"{}\",\n  \
         restitution_combine: \"{}\",\n}}\n",
        material.friction,
        material.restitution,
        material.density,
        rule_name(material.friction_combine),
        rule_name(material.restitution_combine),
    )
}

#[cfg(test)]
#[path = "physics_material_tests.rs"]
mod tests;
