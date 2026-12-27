//! Reading accessors. Everything is checked before the first byte is read: the shape and the
//! component type, the normalised flag, the stride, the count against its limit, the bytes that come
//! out of all the reads of a model against `output_bytes`, and that the last element ends inside both its view and its buffer, with checked arithmetic. Floats must
//! be finite and indices must be below the vertex count.

use std::borrow::Cow;
use std::cell::Cell;

use atlas_core::{err, Result};

use super::doc::{AccessorDef, Component, GltfDoc, Shape};
use super::{bounds, damaged, within};
use crate::errors::MODEL_NOT_FINITE;

/// What a model may read out of its accessors for each byte of its buffers: shared vertex data is
/// read once for each primitive, and a byte component becomes a float.
const OUTPUT_PER_BYTE: usize = 64; // fixed: far above a real model, below the 100 to 1 of the reader standard
/// Bytes of one number that a read gives (`f32` or `u32`).
const OUTPUT_NUMBER: usize = 4; // fixed: the size of both types

/// The data of a document's accessors.
pub(super) struct Accessors<'a> {
    pub(super) doc: &'a GltfDoc,
    buffers: &'a [Cow<'a, [u8]>],
    /// Bytes read out so far, and the most there may be.
    read: Cell<usize>,
    most: usize,
}

/// Where the elements of an accessor are: the buffer bytes from the first element on, and the
/// distance between elements.
struct Span<'a> {
    data: &'a [u8],
    stride: usize,
    element: usize,
}

fn decode(component: Component, bytes: &[u8], normalized: bool) -> f32 {
    let byte = |at: usize| bytes.get(at).copied().unwrap_or(0);
    let two = || [byte(0), byte(1)];
    match component {
        Component::F32 => f32::from_le_bytes([byte(0), byte(1), byte(2), byte(3)]),
        Component::U8 => f32::from(byte(0)) / if normalized { 255.0 } else { 1.0 },
        Component::I8 => {
            let value = f32::from(i8::from_le_bytes([byte(0)]));
            if normalized {
                (value / 127.0).max(-1.0)
            } else {
                value
            }
        }
        Component::U16 => {
            f32::from(u16::from_le_bytes(two())) / if normalized { 65535.0 } else { 1.0 }
        }
        Component::I16 => {
            let value = f32::from(i16::from_le_bytes(two()));
            if normalized {
                (value / 32767.0).max(-1.0)
            } else {
                value
            }
        }
        // Not a float component: indices are read by `indices`.
        Component::U32 => 0.0,
    }
}

impl<'a> Accessors<'a> {
    /// The accessors of `doc`, whose reads may give `output_bytes` over what the buffers allow.
    pub(super) fn new(doc: &'a GltfDoc, buffers: &'a [Cow<'a, [u8]>], output_bytes: usize) -> Self {
        let held = buffers.iter().map(|data| data.len()).sum::<usize>();
        Self {
            doc,
            buffers,
            read: Cell::new(0),
            most: output_bytes.saturating_add(held.saturating_mul(OUTPUT_PER_BYTE)),
        }
    }

    /// Counts the numbers of `def` before they get memory, and gives how many there are.
    fn numbers(&self, def: &AccessorDef) -> Result<usize> {
        let numbers = def.count.saturating_mul(def.width);
        let read = (self.read.get()).saturating_add(numbers.saturating_mul(OUTPUT_NUMBER));
        within("output_bytes", read, self.most)?;
        self.read.set(read);
        Ok(numbers)
    }

    fn def(&self, index: usize) -> Result<&AccessorDef> {
        self.doc
            .accessors
            .get(index)
            .ok_or_else(|| damaged(format!("accessor {index} does not exist")))
    }

    /// The elements of a defined accessor, checked to lie inside their view and buffer.
    fn span(&self, index: usize, def: &AccessorDef, element: usize) -> Result<Option<Span<'_>>> {
        let Some(view_index) = def.view else {
            return Ok(None);
        };
        let view = &self.doc.views[view_index];
        let buffer = self
            .buffers
            .get(view.buffer)
            .map_or(&[][..], |data| &data[..]);
        let stride = view.stride.unwrap_or(element);
        if stride < element {
            return Err(bounds(format!(
                "accessor {index} has elements of {element} bytes, but its view has a stride of {stride}"
            )));
        }
        let outside = || {
            bounds(format!(
                "accessor {index} reaches past the end of its buffer view or its buffer"
            ))
        };
        let start = view.offset.checked_add(def.offset).ok_or_else(outside)?;
        let view_end = view.offset.checked_add(view.length).ok_or_else(outside)?;
        let end = (def.count - 1)
            .checked_mul(stride)
            .and_then(|gaps| gaps.checked_add(element))
            .and_then(|size| start.checked_add(size))
            .ok_or_else(outside)?;
        if end > view_end || end > buffer.len() {
            return Err(outside());
        }
        Ok(Some(Span {
            data: &buffer[start..],
            stride,
            element,
        }))
    }

    /// The floats of an accessor of the given shape, `width` per element, in order. Integer
    /// components are converted when `allow_normalized` is set and the accessor says they are
    /// normalised. `count_limit` names the limit the element count is held to.
    ///
    /// # Errors
    /// `ATL-IMPORT-0007` for a shape or component type that is not allowed here, `0008` for a
    /// count over the limit, `0009` for a read outside the data and `0010` for NaN or infinity.
    pub(super) fn floats(
        &self,
        index: usize,
        shape: Shape,
        allow_normalized: bool,
        what: &str,
        count_limit: (&str, usize),
    ) -> Result<Vec<f32>> {
        let def = self.def(index)?;
        if def.shape != shape {
            return Err(damaged(format!("{what} has the wrong type of accessor")));
        }
        within(count_limit.0, def.count, count_limit.1)?;
        let allowed = match def.component {
            Component::F32 => !def.normalized,
            Component::U8 | Component::I8 | Component::U16 | Component::I16 => {
                allow_normalized && def.normalized
            }
            Component::U32 => false,
        };
        if !allowed {
            return Err(damaged(format!(
                "{what} has a component type or normalised flag that is not allowed for it"
            )));
        }
        let size = def.component.size();
        let span = self.span(index, def, size * def.width)?;
        let numbers = self.numbers(def)?;
        let mut out = Vec::with_capacity(numbers);
        match span {
            None => out.resize(numbers, 0.0),
            Some(span) => {
                for element in 0..def.count {
                    let base = element * span.stride;
                    for part in 0..def.width {
                        let at = base + part * size;
                        out.push(decode(
                            def.component,
                            &span.data[at..at + size],
                            def.normalized,
                        ));
                    }
                }
            }
        }
        if out.iter().any(|value| !value.is_finite()) {
            return Err(err!(MODEL_NOT_FINITE, what = what));
        }
        Ok(out)
    }

    /// The unsigned whole numbers of an accessor (bytes, shorts or words, not normalised),
    /// `width` per element, in order; the caller has checked the shape. An accessor without a
    /// view is zeros.
    ///
    /// # Errors
    /// `ATL-IMPORT-0007` for a component type that is not unsigned or is normalised, `0008`
    /// for a count over the limit and `0009` for a read outside the data.
    pub(super) fn uints(
        &self,
        index: usize,
        what: &str,
        count_limit: (&str, usize),
    ) -> Result<Vec<u32>> {
        let def = self.def(index)?;
        if def.normalized
            || !matches!(
                def.component,
                Component::U8 | Component::U16 | Component::U32
            )
        {
            return Err(damaged(format!(
                "{what} must be unsigned whole numbers, not normalised"
            )));
        }
        within(count_limit.0, def.count, count_limit.1)?;
        let size = def.component.size();
        let span = self.span(index, def, size * def.width)?;
        let numbers = self.numbers(def)?;
        let Some(span) = span else {
            return Ok(vec![0; numbers]);
        };
        let mut out = Vec::with_capacity(numbers);
        for element in 0..def.count {
            for part in 0..def.width {
                let at = element * span.stride + part * size;
                let bytes = &span.data[at..at + size];
                out.push(match def.component {
                    Component::U8 => u32::from(bytes[0]),
                    Component::U16 => u32::from(u16::from_le_bytes([bytes[0], bytes[1]])),
                    _ => u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
                });
            }
        }
        Ok(out)
    }

    /// The indices of an accessor, each below `vertices`.
    ///
    /// # Errors
    /// As [`Accessors::floats`], and `0009` for an index that is not below `vertices`.
    pub(super) fn indices(
        &self,
        index: usize,
        vertices: usize,
        count_limit: usize,
    ) -> Result<Vec<u32>> {
        let def = self.def(index)?;
        if def.shape != Shape::Scalar
            || def.normalized
            || !matches!(
                def.component,
                Component::U8 | Component::U16 | Component::U32
            )
        {
            return Err(damaged(
                "an index accessor must be scalar and unsigned, not normalised",
            ));
        }
        within("index_count", def.count, count_limit)?;
        let size = def.component.size();
        let span = self
            .span(index, def, size)?
            .ok_or_else(|| damaged("an index accessor has no buffer view"))?;
        let mut out = Vec::with_capacity(self.numbers(def)?);
        for element in 0..def.count {
            let at = element * span.stride;
            let bytes = &span.data[at..at + span.element];
            let value = match def.component {
                Component::U8 => u32::from(bytes[0]),
                Component::U16 => u32::from(u16::from_le_bytes([bytes[0], bytes[1]])),
                _ => u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]),
            };
            if value as usize >= vertices {
                return Err(bounds(format!(
                    "index {element} is {value}, but the primitive has {vertices} vertices"
                )));
            }
            out.push(value);
        }
        Ok(out)
    }
}
