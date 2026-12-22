//! Where an entity of a scene text is ([design](../../../../docs/design/studio/scene-grouping.md)
//! section 2.3): its local transform read as the loader reads it, its world matrix over the
//! parent links, and the transform text to write so it keeps its world place under another
//! parent. Everything is computed in `Real` (`f64` by default).
//!
//! - When the old and the new parent frame differ only by a translation, the new local transform
//!   is the old one with that translation added: rotation and scale keep their text bit for bit,
//!   and the position changes by one addition (within one rounding of the larger coordinate).
//! - Otherwise the new local matrix is `inverse(new parent world) * old world`, split into a
//!   position, rotation and scale; a matrix those cannot hold (a shear: a turned child under a
//!   parent with a non-uniform scale) is refused with `ATL-PROJECT-0041` and nothing changes.
//! - Only the parts that change are written, so an unchanged rotation keeps its text exactly.

use atlas_core::{err, Result};
use atlas_format::{Editor, Step};
use atlas_math::{Mat4, Quat, Real, Transform, Vec3};
use atlas_reflect::{Reflect, Value};

use crate::errors::KEEP_WORLD_SHEAR;
use crate::scene::{EntityRow, Index};
use crate::scene_edit::{entity_steps, field, refuse};

pub(crate) const TRANSFORM: &str = "transform"; // fixed: the field of an entity row that places it
/// A split matrix that differs from the matrix by more than this, relative to its largest
/// entry, held a shear (rounding stays near 1e-16 in `f64`, 1e-7 in `f32`).
const SHEAR_TOLERANCE: Real = 1e-5; // fixed: far above rounding, far below any real shear

/// `[x, y, z]` (or four) finite numbers, as the scene loader reads them.
fn numbers<const N: usize>(id: &str, part: &str, value: &Value) -> Result<[Real; N]> {
    let bad = || {
        refuse(format!(
            "`{id}` has a {TRANSFORM}.{part} that is not {N} numbers"
        ))
    };
    let Value::List(items) = value else {
        return Err(bad());
    };
    if items.len() != N {
        return Err(bad());
    }
    let mut out: [Real; N] = [0.0; N];
    for (slot, item) in out.iter_mut().zip(items) {
        if !matches!(item, Value::Float(_) | Value::Int(_) | Value::UInt(_)) {
            return Err(bad());
        }
        slot.apply(item).map_err(|_| bad())?;
        if !slot.is_finite() {
            return Err(bad());
        }
    }
    Ok(out)
}

/// The local transform a value of the `transform` field stands for: each part optional, the
/// rotation divided by its length (as the loader does, so the bits match a run's).
pub(crate) fn transform_of(id: &str, value: &Value) -> Result<Transform> {
    let Value::Struct(parts) = value else {
        return Err(refuse(format!("the {TRANSFORM} of `{id}` is not a struct")));
    };
    let mut out = Transform::default();
    for (name, part) in parts {
        match name.as_str() {
            "position" => out.translation = Vec3::from_array(numbers::<3>(id, name, part)?),
            "scale" => {
                let s = numbers::<3>(id, name, part)?;
                if s.contains(&0.0) {
                    return Err(refuse(format!("the scale of `{id}` has a zero")));
                }
                out.scale = Vec3::from_array(s);
            }
            "rotation" => {
                let q = Quat::from_array(numbers::<4>(id, name, part)?);
                let length = q.length();
                if !length.is_finite() || length == 0.0 {
                    return Err(refuse(format!("the rotation of `{id}` is zero")));
                }
                out.rotation = q / length;
            }
            other => {
                return Err(refuse(format!(
                "`{id}` has `{other}` in its {TRANSFORM}, which has position, rotation and scale"
            )))
            }
        }
    }
    Ok(out)
}

/// The local transform of a row (the identity when it has none).
pub(crate) fn local_of(row: &EntityRow) -> Result<Transform> {
    row.fields
        .iter()
        .find(|(name, _)| name == TRANSFORM)
        .map_or(Ok(Transform::default()), |(_, value)| {
            transform_of(&row.id, value)
        })
}

fn row<'a>(index: &'a Index, id: &str) -> Result<&'a EntityRow> {
    index
        .entities
        .iter()
        .find(|e| e.id == id)
        .ok_or_else(|| refuse(format!("no entity `{id}`")))
}

/// The world matrix of the frame `parent` gives its children (the identity at the root).
pub(crate) fn frame_of(index: &Index, parent: Option<&str>) -> Result<Mat4> {
    let mut chain = Vec::new();
    let mut at = parent;
    // The index refuses parent links with a cycle when it reads the text, so this ends.
    while let Some(id) = at {
        let entity = row(index, id)?;
        chain.push(local_of(entity)?.matrix());
        at = entity.parent.as_deref();
    }
    // Root first, as the hierarchy pass multiplies.
    Ok(chain
        .iter()
        .rev()
        .fold(Mat4::IDENTITY, |world, local| world * *local))
}

/// The world matrix of the entity.
pub(crate) fn world_of(index: &Index, id: &str) -> Result<Mat4> {
    let entity = row(index, id)?;
    Ok(frame_of(index, entity.parent.as_deref())? * local_of(entity)?.matrix())
}

/// Whether `m` only moves: its turn and scale part is exactly the identity.
fn only_moves(m: &Mat4) -> bool {
    m.x_axis == atlas_math::Vec4::X
        && m.y_axis == atlas_math::Vec4::Y
        && m.z_axis == atlas_math::Vec4::Z
}

/// `m` as a position, rotation and scale.
///
/// # Errors
/// `ATL-PROJECT-0041` naming `id` and `parent` when `m` has a shear or no volume.
pub(crate) fn split(m: &Mat4, id: &str, parent: &str) -> Result<Transform> {
    let shear = || err!(KEEP_WORLD_SHEAR, id = id, parent = parent);
    let (scale, rotation, translation) = m.to_scale_rotation_translation();
    let back = Mat4::from_scale_rotation_translation(scale, rotation, translation);
    let (a, b) = (m.to_cols_array(), back.to_cols_array());
    let largest = a[..12].iter().fold(0.0, |most: Real, v| most.max(v.abs()));
    let worst = a[..12]
        .iter()
        .zip(&b[..12])
        .fold(0.0, |most: Real, (x, y)| most.max((x - y).abs()));
    // A matrix with no volume splits into a rotation that is not finite.
    let finite = scale.is_finite() && rotation.is_finite() && translation.is_finite();
    if !finite || worst > SHEAR_TOLERANCE * largest {
        return Err(shear());
    }
    Ok(Transform {
        translation,
        rotation,
        scale,
    })
}

/// The local transform under the frame `to` that keeps the world place of `local` under the
/// frame `from` (module comment).
///
/// # Errors
/// `ATL-PROJECT-0041` naming `id` and `parent`.
pub(crate) fn rebase(
    local: &Transform,
    from: &Mat4,
    to: &Mat4,
    id: &str,
    parent: &str,
) -> Result<Transform> {
    if from == to {
        return Ok(*local);
    }
    let relative = to.inverse() * *from;
    if only_moves(&relative) {
        return Ok(Transform {
            translation: relative.w_axis.truncate() + local.translation,
            ..*local
        });
    }
    split(&(relative * local.matrix()), id, parent)
}

pub(crate) fn list(values: &[Real]) -> Value {
    Value::List(values.iter().map(Reflect::to_value).collect())
}

/// One write of a transform part.
pub(crate) enum Write {
    /// Replace the value at these steps.
    Replace(Vec<Step>, Value),
    /// Add the field to the struct at these steps.
    Insert(Vec<Step>, String, Value),
}

/// The writes that turn the transform of the row at `at` from `old` (what it holds) into `new`:
/// only the parts that differ, the field added when the row has none.
pub(crate) fn writes(row: &EntityRow, at: usize, old: &Transform, new: &Transform) -> Vec<Write> {
    let mut parts = Vec::new();
    if new.translation != old.translation {
        parts.push(("position", list(&new.translation.to_array())));
    }
    if new.rotation != old.rotation {
        parts.push(("rotation", list(&new.rotation.to_array())));
    }
    if new.scale != old.scale {
        parts.push(("scale", list(&new.scale.to_array())));
    }
    let mut steps = entity_steps(at);
    let Some((_, held)) = row.fields.iter().find(|(name, _)| name == TRANSFORM) else {
        if parts.is_empty() {
            return Vec::new();
        }
        let value = Value::Struct(parts.into_iter().map(|(n, v)| (n.to_owned(), v)).collect());
        return vec![Write::Insert(steps, TRANSFORM.to_owned(), value)];
    };
    steps.push(field(TRANSFORM));
    parts
        .into_iter()
        .map(|(name, value)| {
            if held.field(name).is_some() {
                let mut path = steps.clone();
                path.push(field(name));
                Write::Replace(path, value)
            } else {
                Write::Insert(steps.clone(), name.to_owned(), value)
            }
        })
        .collect()
}

/// Applies the writes to `text`: the replacements in one pass, then the added fields.
pub(crate) fn apply(file: &str, text: &str, writes: Vec<Write>) -> Result<String> {
    let editor = Editor::new(file);
    let mut replace = Vec::new();
    let mut insert = Vec::new();
    for write in writes {
        match write {
            Write::Replace(steps, value) => replace.push((steps, value)),
            Write::Insert(steps, name, value) => insert.push((steps, name, value)),
        }
    }
    let mut out = if replace.is_empty() {
        text.to_owned()
    } else {
        editor.set_many(text, &replace)?
    };
    for (steps, name, value) in insert {
        out = editor.insert_field(&out, &steps, &name, &value)?;
    }
    Ok(out)
}
