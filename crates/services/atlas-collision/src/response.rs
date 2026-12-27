//! The response matrix: what each pair of layers does when their colliders overlap.
//!
//! Layers are the 32 bits of [`crate::Collider::layers`]. The matrix gives every pair of layers
//! one [`Response`]; it is symmetric and every pair collides until told otherwise. The broad
//! phase drops the pairs that ignore each other before the narrow phase; a pair that only
//! senses reports sensor events instead of a solid contact. The project names its layers in the
//! settings (`collision.layer_names`) and writes the table as text (`collision.response`), for
//! example `solid:probe=sense, solid:passive=ignore`; a layer can also be named by its number.

use atlas_core::{err, Result};

use crate::errors::{BAD_LAYER_SETTING, UNKNOWN_LAYER};

/// How many layers there are (the bits of a `u32`).
// fixed: the width of the layer mask
const LAYERS: usize = 32;

/// What a pair of layers does when their colliders overlap.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Response {
    /// Nothing: the pair is dropped in the broad phase.
    Ignore,
    /// Sensor events both ways (`Enter` and `Exit`), no solid contact.
    Sense,
    /// A solid contact (the default).
    Collide,
}

/// The response of every pair of layers (symmetric; every pair collides by default).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ResponseMatrix {
    /// Bit `j` of row `i`: layers `i` and `j` ignore each other.
    ignore: [u32; LAYERS],
    /// Bit `j` of row `i`: layers `i` and `j` only sense each other.
    sense: [u32; LAYERS],
}

impl Default for ResponseMatrix {
    fn default() -> Self {
        Self::new()
    }
}

impl ResponseMatrix {
    /// A matrix in which every pair collides.
    #[must_use]
    pub fn new() -> Self {
        Self {
            ignore: [0; LAYERS],
            sense: [0; LAYERS],
        }
    }

    /// Whether every pair collides (the world then skips the matrix entirely).
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::new()
    }

    /// Sets the response of layers `a` and `b` (numbers 0 to 31) both ways; returns `false`, and
    /// changes nothing, if a number is out of range.
    pub fn set(&mut self, a: u32, b: u32, response: Response) -> bool {
        let (Ok(i), Ok(j)) = (usize::try_from(a), usize::try_from(b)) else {
            return false;
        };
        if i >= LAYERS || j >= LAYERS {
            return false;
        }
        for (row, column) in [(i, j), (j, i)] {
            let bit = 1_u32 << column;
            self.ignore[row] &= !bit;
            self.sense[row] &= !bit;
            match response {
                Response::Ignore => self.ignore[row] |= bit,
                Response::Sense => self.sense[row] |= bit,
                Response::Collide => {}
            }
        }
        true
    }

    /// The response of layers `a` and `b` (numbers 0 to 31; out of range is `Collide`).
    #[must_use]
    pub fn get(&self, a: u32, b: u32) -> Response {
        let i = usize::try_from(a).unwrap_or(LAYERS);
        if i >= LAYERS || b >= 32 {
            return Response::Collide;
        }
        let bit = 1_u32 << b;
        if self.ignore[i] & bit != 0 {
            Response::Ignore
        } else if self.sense[i] & bit != 0 {
            Response::Sense
        } else {
            Response::Collide
        }
    }

    /// The response of two colliders on the layer masks `a` and `b`: the most permissive answer
    /// of all their layer pairs (like the masks, a shared layer pair is enough), and `Ignore` if
    /// either has no layer.
    #[must_use]
    pub fn response(&self, a: u32, b: u32) -> Response {
        let (mut collide, mut sense) = (0_u32, 0_u32);
        let mut rest = a;
        while rest != 0 {
            let i = rest.trailing_zeros() as usize;
            rest &= rest - 1;
            collide |= !(self.ignore[i] | self.sense[i]);
            sense |= self.sense[i];
        }
        if collide & b != 0 {
            Response::Collide
        } else if sense & b != 0 {
            Response::Sense
        } else {
            Response::Ignore
        }
    }

    /// Reads the matrix from its two settings: `names`, up to 32 distinct layer names separated
    /// by commas (name `k` is layer `k`), and `entries`, separated by commas, each
    /// `layer:layer=collide|sense|ignore` where a layer is a name or a number from 0 to 31.
    /// Spaces around the parts and empty entries are ignored; a later entry for the same pair
    /// replaces an earlier one.
    ///
    /// # Errors
    /// `ATL-COLL-0003` for a layer the names do not list (or a number above 31) and
    /// `ATL-COLL-0004` for a malformed name list or entry.
    pub fn parse(names: &str, entries: &str) -> Result<Self> {
        let names = layer_names(names)?;
        let mut matrix = Self::new();
        for entry in entries.split(',').map(str::trim).filter(|e| !e.is_empty()) {
            let malformed = || err!(BAD_LAYER_SETTING, entry = entry);
            let (pair, response) = entry.split_once('=').ok_or_else(malformed)?;
            let (a, b) = pair.split_once(':').ok_or_else(malformed)?;
            let response = match response.trim() {
                "collide" => Response::Collide,
                "sense" => Response::Sense,
                "ignore" => Response::Ignore,
                _ => return Err(malformed()),
            };
            let (a, b) = (layer(&names, a.trim())?, layer(&names, b.trim())?);
            matrix.set(a, b, response);
        }
        Ok(matrix)
    }
}

/// The layer names, checked: distinct, at most 32, made of lowercase letters, digits, `_` and
/// `-`, and not starting with a digit (numbers name layers by position).
fn layer_names(text: &str) -> Result<Vec<&str>> {
    let names: Vec<&str> = text
        .split(',')
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .collect();
    for (k, name) in names.iter().enumerate() {
        let valid = name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
            && !name.starts_with(|c: char| c.is_ascii_digit());
        if !valid || names[..k].contains(name) || k >= LAYERS {
            return Err(err!(BAD_LAYER_SETTING, entry = *name));
        }
    }
    Ok(names)
}

/// The number of a layer named by `name` or by its number.
fn layer(names: &[&str], name: &str) -> Result<u32> {
    let found = match names.iter().position(|n| *n == name) {
        Some(k) => u32::try_from(k).ok(),
        None => name.parse::<u32>().ok().filter(|k| *k < 32),
    };
    found.ok_or_else(|| err!(UNKNOWN_LAYER, name = name))
}

#[cfg(test)]
#[path = "response_tests.rs"]
mod tests;
