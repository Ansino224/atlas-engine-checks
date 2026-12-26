//! The section `physics` of a save (features `physics` and `saves`; L-save-06, SV-4): what the
//! physics world holds beyond the components the world section keeps, so a load goes on as the
//! run that saved. A body's place is its entity's `LocalTransform`, in the world section.
//! Entities are written as their exact identifiers (index and generation), which the world
//! section restores.
//!
//! Version 2 (SV-4) is a text document, a zero byte, then the backend's whole state in its own
//! bytes (`PhysicsBackend::encode_state`: contacts, warm starts, islands and sleep timers, joints
//! made by code). The text names the body of every entity (`handles`, the backend's raw id),
//! which reattaches the backend's bodies to the same entities after a load, in a new process
//! too, and the entities refused a body. It also keeps what version 1 kept, which a build that
//! cannot read the backend's bytes (another backend or release) falls back to.
//!
//! ```text
//! //! atlas physics_state 2
//! { bodies: [ { index: 2, generation: 0, linear: [1.0, -2.5, 0.0], angular: [0.0, 0.0, 0.0],
//!               sleeping: false } ],
//!   characters: [ { index: 3, generation: 0, position: [3.0, 0.92, -3.0], vertical_speed: 0.0,
//!                   ground: { index: 0, generation: 0, normal: [0.0, 1.0, 0.0],
//!                             position: [0.0, -0.5, 0.0], rotation: [0.0, 0.0, 0.0, 1.0] } } ],
//!   handles: [ { index: 2, generation: 0, body: 4294967296 } ],
//!   refused: [ { index: 6, generation: 0 } ],
//!   joints: [ { index: 2, generation: 0, joint: 0 }, { index: 7, generation: 0 } ] }
//! \0 the backend's bytes
//! ```
//!
//! `joints` (PH-12) names the backend's joint of every entity with a `Joint` component, or none
//! while it waits for a body. A save with no such entity, or written before it, has no list.
//!
//! Version 1 is the text alone, without `handles` and `refused`: a load rebuilds every body from
//! its components with the saved motion, and says once that contacts and sleep start anew.

use std::collections::{BTreeMap, BTreeSet};

use atlas_core::{err, AtlasError, Result};
use atlas_format::{Document, Header};
use atlas_math::{Quat, Real, Vec3};
use atlas_reflect::Value;
use atlas_replay::{own_text, read_own_text};
use atlas_save::errors::BAD_WORLD;

use crate::run_state::check_finite;

/// The document type in the header.
const PHYSICS_STATE_TYPE: &str = "physics_state"; // fixed: the format name of formats.toml
/// The version this build writes and reads.
pub(crate) const PHYSICS_STATE_VERSION: u32 = 2; // fixed: the schema version of the section
/// Ends the text of version 2; the backend's bytes follow.
const TEXT_END: u8 = 0; // fixed: never in a text document

/// An entity's exact identifier: its index and generation.
pub(crate) type Key = (u32, u32);

/// The motion of a dynamic body.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BodyMotion {
    /// Linear velocity (m/s).
    pub(crate) linear: Vec3,
    /// Angular velocity (rad/s).
    pub(crate) angular: Vec3,
    /// Asleep.
    pub(crate) sleeping: bool,
}

/// What a character stands on: the body's entity and the body's pose at the end of the step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GroundAt {
    /// The entity of the body.
    pub(crate) entity: Key,
    /// The surface normal under the character.
    pub(crate) normal: Vec3,
    /// The body's position.
    pub(crate) position: Vec3,
    /// The body's rotation.
    pub(crate) rotation: Quat,
}

/// The state of a character.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CharacterAt {
    /// The centre of the capsule.
    pub(crate) position: Vec3,
    /// Speed along its up (m/s).
    pub(crate) vertical_speed: Real,
    /// What it stands on; `None` in the air.
    pub(crate) ground: Option<GroundAt>,
}

/// The physics section of a save, by entity.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct PhysicsMotion {
    /// The dynamic bodies.
    pub(crate) bodies: BTreeMap<Key, BodyMotion>,
    /// The characters.
    pub(crate) characters: BTreeMap<Key, CharacterAt>,
    /// The backend's raw body of every entity with a body (version 2).
    pub(crate) handles: BTreeMap<Key, u64>,
    /// The entities refused a body (version 2).
    pub(crate) refused: BTreeSet<Key>,
    /// The backend's raw joint of every entity with a `Joint`, `None` while it waits (version 2).
    pub(crate) joints: BTreeMap<Key, Option<u64>>,
}

/// A `Real` widened (exactly) to the document's float; generic so one line builds in both
/// precisions.
fn widen<T: Into<f64>>(value: T) -> f64 {
    value.into()
}

fn real(value: Real) -> Value {
    Value::Float(widen(value))
}

fn list(values: &[Real]) -> Value {
    Value::List(values.iter().copied().map(real).collect())
}

fn key_fields(key: Key) -> Vec<(String, Value)> {
    vec![
        ("index".to_owned(), Value::UInt(u64::from(key.0))),
        ("generation".to_owned(), Value::UInt(u64::from(key.1))),
    ]
}

/// The bytes of the section: the text of `motion`, then the backend's `exact` state.
///
/// # Errors
/// `ATL-SAVE-0011` for a number that is not finite, which no load would read.
pub(crate) fn physics_state_bytes(motion: &PhysicsMotion, exact: &[u8]) -> Result<Vec<u8>> {
    let mut out = physics_state_text(motion)?.into_bytes();
    out.push(TEXT_END);
    out.extend_from_slice(exact);
    Ok(out)
}

/// The text of `motion`.
///
/// # Errors
/// `ATL-SAVE-0011` for a number that is not finite, which no load would read.
fn physics_state_text(motion: &PhysicsMotion) -> Result<String> {
    let bodies = motion
        .bodies
        .iter()
        .map(|(key, body)| {
            let mut fields = key_fields(*key);
            fields.push(("linear".to_owned(), list(&body.linear.to_array())));
            fields.push(("angular".to_owned(), list(&body.angular.to_array())));
            fields.push(("sleeping".to_owned(), Value::Bool(body.sleeping)));
            Value::Struct(fields)
        })
        .collect();
    let characters = motion
        .characters
        .iter()
        .map(|(key, character)| {
            let mut fields = key_fields(*key);
            fields.push(("position".to_owned(), list(&character.position.to_array())));
            fields.push(("vertical_speed".to_owned(), real(character.vertical_speed)));
            if let Some(ground) = character.ground {
                let mut on = key_fields(ground.entity);
                on.push(("normal".to_owned(), list(&ground.normal.to_array())));
                on.push(("position".to_owned(), list(&ground.position.to_array())));
                on.push(("rotation".to_owned(), list(&ground.rotation.to_array())));
                fields.push(("ground".to_owned(), Value::Struct(on)));
            }
            Value::Struct(fields)
        })
        .collect();
    let handles = motion
        .handles
        .iter()
        .map(|(key, body)| {
            let mut fields = key_fields(*key);
            fields.push(("body".to_owned(), Value::UInt(*body)));
            Value::Struct(fields)
        })
        .collect();
    let refused = motion
        .refused
        .iter()
        .map(|key| Value::Struct(key_fields(*key)))
        .collect();
    let mut lists = vec![
        ("bodies".to_owned(), Value::List(bodies)),
        ("characters".to_owned(), Value::List(characters)),
        ("handles".to_owned(), Value::List(handles)),
        ("refused".to_owned(), Value::List(refused)),
    ];
    if !motion.joints.is_empty() {
        let joints = motion.joints.iter().map(|(key, joint)| {
            let mut fields = key_fields(*key);
            fields.extend(joint.map(|joint| ("joint".to_owned(), Value::UInt(joint))));
            Value::Struct(fields)
        });
        lists.push(("joints".to_owned(), Value::List(joints.collect())));
    }
    let value = Value::Struct(lists);
    check_finite("the physics", &value)?;
    own_text(&Document {
        header: Header {
            doc_type: PHYSICS_STATE_TYPE.to_owned(),
            version: PHYSICS_STATE_VERSION,
            schema: None,
        },
        value,
    })
}

/// A number of the document as a `Real` (a float, or a whole number written without a point);
/// an f32 build reads back exactly the values it wrote widened.
fn number(value: &Value) -> Option<Real> {
    let wide = match value {
        Value::Float(f) => *f,
        Value::Int(i) => *i as f64,
        Value::UInt(u) => *u as f64,
        _ => return None,
    };
    wide.is_finite().then_some(wide as Real)
}

fn numbers<const N: usize>(value: Option<&Value>) -> Option<[Real; N]> {
    let Some(Value::List(items)) = value else {
        return None;
    };
    if items.len() != N {
        return None;
    }
    let mut out = [0.0; N];
    for (slot, item) in out.iter_mut().zip(items) {
        *slot = number(item)?;
    }
    Some(out)
}

fn vec3(value: Option<&Value>) -> Option<Vec3> {
    numbers::<3>(value).map(Vec3::from_array)
}

/// An identifier part: the document reads a whole number without a sign as unsigned (a
/// negative one is never an identifier).
fn whole(value: Option<&Value>) -> Option<u32> {
    match value? {
        Value::UInt(u) => u32::try_from(*u).ok(),
        _ => None,
    }
}

fn key_of(value: &Value) -> Option<Key> {
    Some((
        whole(value.field("index"))?,
        whole(value.field("generation"))?,
    ))
}

fn body_of(value: &Value) -> Option<(Key, BodyMotion)> {
    let Some(Value::Bool(sleeping)) = value.field("sleeping") else {
        return None;
    };
    let motion = BodyMotion {
        linear: vec3(value.field("linear"))?,
        angular: vec3(value.field("angular"))?,
        sleeping: *sleeping,
    };
    Some((key_of(value)?, motion))
}

fn ground_of(value: &Value) -> Option<GroundAt> {
    Some(GroundAt {
        entity: key_of(value)?,
        normal: vec3(value.field("normal"))?,
        position: vec3(value.field("position"))?,
        rotation: Quat::from_array(numbers::<4>(value.field("rotation"))?),
    })
}

fn character_of(value: &Value) -> Option<(Key, CharacterAt)> {
    let ground = match value.field("ground") {
        None => None,
        Some(ground) => Some(ground_of(ground)?),
    };
    let character = CharacterAt {
        position: vec3(value.field("position"))?,
        vertical_speed: number(value.field("vertical_speed")?)?,
        ground,
    };
    Some((key_of(value)?, character))
}

fn handle_of(value: &Value) -> Option<(Key, u64)> {
    let Some(Value::UInt(body)) = value.field("body") else {
        return None;
    };
    Some((key_of(value)?, *body))
}

fn joint_of(value: &Value) -> Option<(Key, Option<u64>)> {
    let joint = match value.field("joint") {
        None => None,
        Some(Value::UInt(joint)) => Some(*joint),
        Some(_) => return None,
    };
    Some((key_of(value)?, joint))
}

/// A list field of a document, every item read by `item`; `None` for a field that is not a
/// list or an item that does not read.
fn items<T>(value: &Value, name: &str, item: impl Fn(&Value) -> Option<T>) -> Option<Vec<T>> {
    let Some(Value::List(list)) = value.field(name) else {
        return None;
    };
    list.iter().map(item).collect()
}

/// Reads the section of the save `file`: the motion, and the backend's bytes of a version 2
/// section (`None` for version 1).
///
/// # Errors
/// `ATL-SAVE-0010` for a section that is not this document; the errors of the format.
pub(crate) fn physics_state_of<'a>(
    file: &str,
    bytes: &'a [u8],
) -> Result<(PhysicsMotion, Option<&'a [u8]>)> {
    let bad = || -> AtlasError {
        let reason = "its physics section is not a physics state";
        err!(BAD_WORLD, file = file, reason = reason)
    };
    let (text, exact) = match bytes.iter().position(|b| *b == TEXT_END) {
        Some(end) => (&bytes[..end], Some(&bytes[end + 1..])),
        None => (bytes, None),
    };
    let text = std::str::from_utf8(text).map_err(|_| bad())?;
    let document = read_own_text(file, text)?;
    if document.header.doc_type != PHYSICS_STATE_TYPE {
        return Err(bad());
    }
    document.expect_version(file, PHYSICS_STATE_VERSION)?;
    let value = &document.value;
    let mut motion = PhysicsMotion {
        bodies: items(value, "bodies", body_of)
            .ok_or_else(bad)?
            .into_iter()
            .collect(),
        characters: items(value, "characters", character_of)
            .ok_or_else(bad)?
            .into_iter()
            .collect(),
        ..PhysicsMotion::default()
    };
    // Version 1 has no backend's bytes; version 2 always has them.
    if (document.header.version == 1) != exact.is_none() {
        return Err(bad());
    }
    if document.header.version > 1 {
        motion.handles = items(value, "handles", handle_of)
            .ok_or_else(bad)?
            .into_iter()
            .collect();
        motion.refused = items(value, "refused", key_of)
            .ok_or_else(bad)?
            .into_iter()
            .collect();
        if value.field("joints").is_some() {
            motion.joints = items(value, "joints", joint_of)
                .ok_or_else(bad)?
                .into_iter()
                .collect();
        }
    }
    Ok((motion, exact))
}

#[cfg(test)]
#[path = "physics_state_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "physics_exact_tests.rs"]
mod exact_tests;
