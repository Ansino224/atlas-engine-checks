//! Animation products: the skeleton of a model and each of its clips as the bytes of a pack's entry
//! (EXP-C2), made by the cook from what an importer read and played by a run without one. They hold
//! what the runtime types are made of, so a clip of a pack is the clip of the folder, to the bit.
//!
//! The encoding is that of [`product`](crate::product), and the reader treats the bytes as
//! untrusted in the same way.
//!
//! ```text
//! skeleton `ATLSKELT`, version u32
//!          bones: count, then name text, parent (option: u32), rest translation, rotation and
//!                 scale (10 f32) and inverse bind matrix (16 f32, columns), in the skin's order
//! clip     `ATLCLIPT`, version u32, bones of its skeleton u32
//!          tracks: count, then bone u32, channel (0 translation, 1 rotation, 2 scale),
//!                  interpolation (0 step, 1 linear, 2 cubic spline), times (count, f32) and
//!                  values (count, f32)
//! ```

use atlas_anim::{
    BoneDesc, BoneTransform, Channel, Clip, Interpolation, Matrix, Skeleton, TrackDesc,
};
use atlas_core::Result;

use crate::product::{Reader, Writer};

/// The version of the skeleton product this build writes and the newest it reads.
pub const SKELETON_PRODUCT_VERSION: u32 = 1; // fixed: raised with a fixture and a pack version
/// The version of the clip product this build writes and the newest it reads.
pub const CLIP_PRODUCT_VERSION: u32 = 1; // fixed: raised with a fixture and a pack version
/// The first bytes of a skeleton product.
const SKELETON_MARK: [u8; 8] = *b"ATLSKELT"; // fixed: the layout above
/// The first bytes of a clip product.
const CLIP_MARK: [u8; 8] = *b"ATLCLIPT"; // fixed: the layout above
/// The most tracks of a bone: one per channel.
const BONE_TRACKS: usize = 3; // fixed: the channels of atlas-anim
/// The fewest bytes of a bone: an empty name, no parent and 26 numbers.
const BONE_BYTES: usize = 8 + 1 + 26 * 4; // fixed: the layout above
/// The fewest bytes of a track: one without keys.
const TRACK_BYTES: usize = 4 + 1 + 1 + 8 + 8; // fixed: the layout above

/// An index or a count of the layout: one past what a `u32` holds reads back as no bone.
fn stored(index: usize) -> u32 {
    u32::try_from(index).unwrap_or(u32::MAX)
}

/// The product of the skeleton of `bones`, in the order of the skin.
#[must_use]
pub fn encode_skeleton(bones: &[BoneDesc]) -> Vec<u8> {
    let mut out = Writer(SKELETON_MARK.to_vec());
    out.u32(SKELETON_PRODUCT_VERSION);
    out.count(bones.len());
    for bone in bones {
        out.text(&bone.name);
        out.flag(bone.parent.is_some());
        if let Some(parent) = bone.parent {
            out.u32(stored(parent));
        }
        out.floats([&bone.rest.translation]);
        out.floats([&bone.rest.rotation]);
        out.floats([&bone.rest.scale]);
        out.floats([&bone.inverse_bind]);
    }
    out.0
}

/// The skeleton of a product; `file` names the entry in the errors.
///
/// # Errors
/// `ATL-PACK-0013` for a product that is not whole, is no skeleton or is of another version.
pub fn decode_skeleton(file: &str, bytes: &[u8]) -> Result<Skeleton> {
    let mut reader = Reader::open(file, bytes, SKELETON_MARK, SKELETON_PRODUCT_VERSION)?;
    let count = reader.count(BONE_BYTES)?;
    let bones = (0..count)
        .map(|_| bone(&mut reader))
        .collect::<Result<Vec<BoneDesc>>>()?;
    reader.end()?;
    Skeleton::new(&bones).map_err(|e| reader.damaged(e))
}

fn bone(reader: &mut Reader<'_>) -> Result<BoneDesc> {
    let name = reader.key("")?;
    let parent = if reader.flag()? {
        Some(reader.u32()? as usize)
    } else {
        None
    };
    let rest = BoneTransform {
        translation: reader.floats()?,
        rotation: reader.floats()?,
        scale: reader.floats()?,
    };
    let inverse_bind: Matrix = reader.floats()?;
    Ok(BoneDesc {
        name,
        parent,
        rest,
        inverse_bind,
    })
}

/// The product of the clip of `tracks` for a skeleton of `bones` bones.
#[must_use]
pub fn encode_clip(bones: usize, tracks: &[TrackDesc]) -> Vec<u8> {
    let mut out = Writer(CLIP_MARK.to_vec());
    out.u32(CLIP_PRODUCT_VERSION);
    out.u32(stored(bones));
    out.count(tracks.len());
    for track in tracks {
        out.u32(stored(track.bone));
        out.0.push(match track.channel {
            Channel::Translation => 0,
            Channel::Rotation => 1,
            Channel::Scale => 2,
        });
        out.0.push(match track.interpolation {
            Interpolation::Step => 0,
            Interpolation::Linear => 1,
            Interpolation::CubicSpline => 2,
        });
        for numbers in [&track.times, &track.values] {
            out.count(numbers.len());
            for value in numbers {
                out.0.extend_from_slice(&value.to_le_bytes());
            }
        }
    }
    out.0
}

/// The clip of a product bound to `skeleton`; `file` names the entry in the errors.
///
/// # Errors
/// `ATL-PACK-0013` for a product that is not whole, does not fit the skeleton, cannot be sampled or
/// is of another version.
pub fn decode_clip(file: &str, skeleton: &Skeleton, bytes: &[u8]) -> Result<Clip> {
    let mut reader = Reader::open(file, bytes, CLIP_MARK, CLIP_PRODUCT_VERSION)?;
    let bones = reader.u32()?;
    if bones as usize != skeleton.len() {
        return Err(reader.damaged(format!(
            "it is for a skeleton of {bones} bones, not of {}",
            skeleton.len()
        )));
    }
    let count = reader.count(TRACK_BYTES)?;
    if count > skeleton.len().saturating_mul(BONE_TRACKS) {
        return Err(reader.damaged(format!("{bones} bones have no {count} tracks")));
    }
    let tracks = (0..count)
        .map(|_| track(&mut reader))
        .collect::<Result<Vec<TrackDesc>>>()?;
    reader.end()?;
    Clip::new(skeleton, tracks).map_err(|e| reader.damaged(e))
}

fn track(reader: &mut Reader<'_>) -> Result<TrackDesc> {
    let bone = reader.u32()? as usize;
    let channel = match reader.u8()? {
        0 => Channel::Translation,
        1 => Channel::Rotation,
        2 => Channel::Scale,
        other => return Err(reader.damaged(format!("{other} is not a channel"))),
    };
    let interpolation = match reader.u8()? {
        0 => Interpolation::Step,
        1 => Interpolation::Linear,
        2 => Interpolation::CubicSpline,
        other => return Err(reader.damaged(format!("{other} is not an interpolation"))),
    };
    Ok(TrackDesc {
        bone,
        channel,
        interpolation,
        times: numbers(reader)?,
        values: numbers(reader)?,
    })
}

fn numbers(reader: &mut Reader<'_>) -> Result<Vec<f32>> {
    let count = reader.count(size_of::<f32>())?;
    (0..count).map(|_| reader.float()).collect()
}
