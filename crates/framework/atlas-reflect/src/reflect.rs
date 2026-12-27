//! The `Reflect` trait, type information and the `reflect!` macro.

use std::any::Any;

use atlas_core::{AtlasError, Result};

use crate::{TypeInfo, Value, ValueSink};

/// Type whose properties can be read and written dynamically.
pub trait Reflect: Any + Send + Sync {
    /// Dynamic value with the current contents.
    fn to_value(&self) -> Value;

    /// Applies a dynamic value. In a struct only the named fields change.
    ///
    /// # Errors
    /// `NotFound` if it names a field that does not exist (before changing anything) and
    /// `InvalidArgument` if the value does not fit the type.
    fn apply(&mut self, value: &Value) -> Result<()>;

    /// Field by name.
    fn field(&self, _name: &str) -> Option<&dyn Reflect> {
        None
    }

    /// Field by name, mutable.
    fn field_mut(&mut self, _name: &str) -> Option<&mut dyn Reflect> {
        None
    }

    /// Element by position.
    fn index(&self, _index: usize) -> Option<&dyn Reflect> {
        None
    }

    /// Element by position, mutable.
    fn index_mut(&mut self, _index: usize) -> Option<&mut dyn Reflect> {
        None
    }

    /// The place of the field `name` in the paths of [`Reflect::bits`]. `None`, as by default,
    /// for no such field or a type that is only read by name.
    fn place(&self, _name: &str) -> Option<usize> {
        None
    }

    /// The number or `bool` at the end of `path` (a [`place`](Self::place) for each struct on
    /// the way, none for the value itself) as the bits of its own type, zero-extended. `None`, as
    /// by default, when there is none there. One call where `field` and a downcast are three.
    fn bits(&self, _path: &[usize]) -> Option<u64> {
        None
    }

    /// Writes what [`Reflect::bits`] reads; `false`, with nothing changed, where it gives `None`.
    fn set_bits(&mut self, _path: &[usize], _bits: u64) -> bool {
        false
    }

    /// Runs a loop over many values that hold this one, for its leaf at `path`: `get` and
    /// `get_mut` lead from the value of a row to this one. The default walks `path` in each row;
    /// `reflect!` finds the leaf once, so that the loop knows its place in memory.
    #[doc(hidden)]
    fn at_leaf<C, L: LeafLoop<C>>(
        path: &[usize],
        get: impl Fn(&C) -> &Self + Copy,
        get_mut: impl Fn(&mut C) -> &mut Self + Copy,
        run: L,
    ) -> L::Out
    where
        Self: Sized,
    {
        run.run(
            |row| get(row).bits(path),
            |row, bits| write_bits(get_mut(row), path, bits),
        )
    }

    /// Streams the contents to `sink` without building a [`Value`]. The default goes through
    /// [`Reflect::to_value`]; an override must emit exactly the same sequence.
    fn visit(&self, sink: &mut dyn ValueSink) {
        self.to_value().visit(sink);
    }

    /// View as `Any`.
    fn as_any(&self) -> &dyn Any;

    /// Mutable view as `Any`.
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

/// A loop over the rows of a column for one leaf of them ([`Reflect::at_leaf`]).
#[doc(hidden)]
pub trait LeafLoop<C> {
    /// What it gives.
    type Out;

    /// Runs it with what reads the leaf of a row and what writes it, as [`Reflect::bits`] and
    /// `write_bits` of a row do.
    fn run(
        self,
        read: impl Fn(&C) -> Option<u64>,
        write: impl Fn(&mut C, u64) -> Option<bool>,
    ) -> Self::Out;
}

/// The one write of bits, for a row of a column and for an entity of a world: whether the
/// component holds other bits after it.
#[inline]
pub(crate) fn write_bits<T: Reflect>(component: &mut T, path: &[usize], bits: u64) -> Option<bool> {
    let before = component.bits(path)?;
    if before == bits {
        return Some(false);
    }
    component.set_bits(path, bits);
    // A type narrower than the bits may keep what it had.
    Some(component.bits(path) != Some(before))
}

/// Type that can describe itself.
pub trait Describe: Reflect + Sized {
    /// What a save does with values of this type.
    const PERSISTENCE: crate::Persistence = crate::Persistence::Unclassified;

    /// Description of the type.
    fn type_info() -> TypeInfo;
}

fn mismatch(expected: &str, got: &Value) -> AtlasError {
    AtlasError::InvalidArgument(format!("expected {expected}, got {got:?}"))
}

macro_rules! impl_any {
    () => {
        fn as_any(&self) -> &dyn Any {
            self
        }

        fn as_any_mut(&mut self) -> &mut dyn Any {
            self
        }
    };
}

/// `bits` and `set_bits` of a value without fields.
macro_rules! impl_bits {
    (|$v:ident| $to:expr, |$bits:ident| $from:expr) => {
        #[inline]
        fn bits(&self, path: &[usize]) -> Option<u64> {
            let $v = *self;
            path.is_empty().then_some($to)
        }

        #[inline]
        fn set_bits(&mut self, path: &[usize], $bits: u64) -> bool {
            if path.is_empty() {
                *self = $from;
            }
            path.is_empty()
        }

        #[inline]
        fn at_leaf<C, L: LeafLoop<C>>(
            path: &[usize],
            get: impl Fn(&C) -> &Self + Copy,
            get_mut: impl Fn(&mut C) -> &mut Self + Copy,
            run: L,
        ) -> L::Out {
            if path.is_empty() {
                run.run(
                    |row| get(row).bits(&[]),
                    |row, bits| write_bits(get_mut(row), &[], bits),
                )
            } else {
                run.run(|_| None, |_, _| None)
            }
        }
    };
}

macro_rules! impl_unsigned {
    ($($t:ty),+) => {$(
        impl Reflect for $t {
            fn to_value(&self) -> Value {
                Value::UInt(u64::try_from(*self).unwrap_or(u64::MAX))
            }

            fn visit(&self, sink: &mut dyn ValueSink) {
                sink.uint(u64::try_from(*self).unwrap_or(u64::MAX));
            }

            impl_bits!(|v| u64::try_from(v).unwrap_or(u64::MAX), |bits| bits as Self);

            fn apply(&mut self, value: &Value) -> Result<()> {
                let parsed = match value {
                    Value::UInt(u) => Self::try_from(*u).ok(),
                    Value::Int(i) => Self::try_from(*i).ok(),
                    other => return Err(mismatch("an integer", other)),
                };
                *self = parsed.ok_or_else(|| {
                    AtlasError::InvalidArgument(format!("{value:?} is out of range for {}", stringify!($t)))
                })?;
                Ok(())
            }

            impl_any!();
        }
    )+};
}

macro_rules! impl_signed {
    ($($t:ty),+) => {$(
        impl Reflect for $t {
            fn to_value(&self) -> Value {
                Value::Int(i64::try_from(*self).unwrap_or(i64::MAX))
            }

            fn visit(&self, sink: &mut dyn ValueSink) {
                sink.int(i64::try_from(*self).unwrap_or(i64::MAX));
            }

            impl_bits!(
                |v| u64::try_from(v.cast_unsigned()).unwrap_or(u64::MAX),
                |bits| bits.cast_signed() as Self
            );

            fn apply(&mut self, value: &Value) -> Result<()> {
                let parsed = match value {
                    Value::Int(i) => Self::try_from(*i).ok(),
                    Value::UInt(u) => Self::try_from(*u).ok(),
                    other => return Err(mismatch("an integer", other)),
                };
                *self = parsed.ok_or_else(|| {
                    AtlasError::InvalidArgument(format!("{value:?} is out of range for {}", stringify!($t)))
                })?;
                Ok(())
            }

            impl_any!();
        }
    )+};
}

macro_rules! impl_float {
    ($($t:ty : $bits:ty),+) => {$(
        impl Reflect for $t {
            fn to_value(&self) -> Value {
                Value::Float(f64::from(*self))
            }

            fn visit(&self, sink: &mut dyn ValueSink) {
                sink.float(f64::from(*self));
            }

            impl_bits!(|v| u64::from(v.to_bits()), |bits| Self::from_bits(bits as $bits));

            fn apply(&mut self, value: &Value) -> Result<()> {
                *self = match value {
                    Value::Float(f) => *f as Self,
                    Value::Int(i) => *i as Self,
                    Value::UInt(u) => *u as Self,
                    other => return Err(mismatch("a number", other)),
                };
                Ok(())
            }

            impl_any!();
        }
    )+};
}

impl_unsigned!(u8, u16, u32, u64, usize);
impl_signed!(i8, i16, i32, i64, isize);
impl_float!(f32: u32, f64: u64);

impl Reflect for bool {
    fn to_value(&self) -> Value {
        Value::Bool(*self)
    }

    fn visit(&self, sink: &mut dyn ValueSink) {
        sink.bool(*self);
    }

    impl_bits!(|v| u64::from(v), |bits| bits != 0);

    fn apply(&mut self, value: &Value) -> Result<()> {
        match value {
            Value::Bool(b) => {
                *self = *b;
                Ok(())
            }
            other => Err(mismatch("a bool", other)),
        }
    }

    impl_any!();
}

impl Reflect for String {
    fn to_value(&self) -> Value {
        Value::Str(self.clone())
    }

    fn visit(&self, sink: &mut dyn ValueSink) {
        sink.str(self);
    }

    fn apply(&mut self, value: &Value) -> Result<()> {
        match value {
            Value::Str(s) => {
                self.clone_from(s);
                Ok(())
            }
            other => Err(mismatch("a string", other)),
        }
    }

    impl_any!();
}

impl<T: Reflect + Default> Reflect for Vec<T> {
    fn to_value(&self) -> Value {
        Value::List(self.iter().map(Reflect::to_value).collect())
    }

    fn visit(&self, sink: &mut dyn ValueSink) {
        sink.begin_list(self.len());
        for element in self {
            element.visit(sink);
        }
    }

    fn apply(&mut self, value: &Value) -> Result<()> {
        let Value::List(items) = value else {
            return Err(mismatch("a list", value));
        };
        let mut next = Vec::with_capacity(items.len());
        for item in items {
            let mut element = T::default();
            element.apply(item)?;
            next.push(element);
        }
        *self = next;
        Ok(())
    }

    fn index(&self, index: usize) -> Option<&dyn Reflect> {
        self.get(index).map(|e| e as &dyn Reflect)
    }

    fn index_mut(&mut self, index: usize) -> Option<&mut dyn Reflect> {
        self.get_mut(index).map(|e| e as &mut dyn Reflect)
    }

    impl_any!();
}

impl<T: Reflect + Default> Reflect for Option<T> {
    fn to_value(&self) -> Value {
        self.as_ref().map_or(Value::Null, Reflect::to_value)
    }

    fn visit(&self, sink: &mut dyn ValueSink) {
        match self {
            Some(inner) => inner.visit(sink),
            None => sink.null(),
        }
    }

    fn apply(&mut self, value: &Value) -> Result<()> {
        if matches!(value, Value::Null) {
            *self = None;
            return Ok(());
        }
        let mut inner = self.take().unwrap_or_default();
        let result = inner.apply(value);
        *self = Some(inner);
        result
    }

    impl_any!();
}

#[doc(hidden)]
pub mod private {
    pub use super::LeafLoop;
    pub use atlas_core::{AtlasError, Result};

    /// [`Reflect::at_leaf`](super::Reflect::at_leaf) of the field two closures lead to: its type
    /// is theirs, which `reflect!` is not made to name.
    #[inline]
    pub fn at_leaf_of<C, F: super::Reflect, L: LeafLoop<C>>(
        path: &[usize],
        get: impl Fn(&C) -> &F + Copy,
        get_mut: impl Fn(&mut C) -> &mut F + Copy,
        run: L,
    ) -> L::Out {
        F::at_leaf(path, get, get_mut, run)
    }
}

/// Implements [`Reflect`] and [`Describe`] for a struct with named fields.
///
/// ```
/// use atlas_reflect::{reflect, Reflect, Value};
///
/// #[derive(Default)]
/// struct Tower { height: f64 }
/// reflect!(Tower { height: f64 });
///
/// let mut t = Tower::default();
/// t.apply(&Value::Struct(vec![("height".into(), Value::Float(3.0))])).unwrap();
/// assert!((t.height - 3.0).abs() < f64::EPSILON);
/// ```
///
/// At least one field is required and each field type must implement [`Reflect`]. A field may
/// carry editor metadata after its type, the [`FieldInfo`](crate::FieldInfo) builders `range`,
/// `step` and `unit` (`intensity: f32 [range(0.0, 1.0e6), step(1.0), unit("cd")]`); it changes
/// neither the values nor the schema hash. A [`Persistence`](crate::Persistence) after the
/// name says what a save does with the type: `reflect!(Tower: Persisted { height: f64 })`.
#[macro_export]
macro_rules! reflect {
    ($name:ident $(: $persist:ident)? { $($field:ident : $ty:ty $([$($meta:ident($($arg:expr),*)),* $(,)?])?),+ $(,)? }) => {
        impl $crate::Reflect for $name {
            fn to_value(&self) -> $crate::Value {
                $crate::Value::Struct(vec![
                    $((stringify!($field).to_string(), $crate::Reflect::to_value(&self.$field))),+
                ])
            }

            // Forced: a wide or nested component passes the compiler's own limit, and then the
            // typed digest of its column calls the sink through its table again (2.6 times slower
            // at 22 words; atlas-replay module page, TG-6).
            #[inline(always)]
            fn visit(&self, sink: &mut dyn $crate::ValueSink) {
                sink.begin_struct([$(stringify!($field)),+].len());
                $(
                    sink.field_name(stringify!($field));
                    $crate::Reflect::visit(&self.$field, sink);
                )+
            }

            fn apply(&mut self, value: &$crate::Value) -> $crate::private::Result<()> {
                let $crate::Value::Struct(fields) = value else {
                    return ::core::result::Result::Err($crate::private::AtlasError::InvalidArgument(format!(
                        "expected a struct for {}, got {value:?}",
                        stringify!($name)
                    )));
                };
                for (name, _) in fields {
                    if !matches!(name.as_str(), $(stringify!($field))|+) {
                        return ::core::result::Result::Err($crate::private::AtlasError::NotFound(format!(
                            "{} has no field `{name}`",
                            stringify!($name)
                        )));
                    }
                }
                for (name, field_value) in fields {
                    match name.as_str() {
                        $(stringify!($field) => $crate::Reflect::apply(&mut self.$field, field_value)?,)+
                        _ => {}
                    }
                }
                ::core::result::Result::Ok(())
            }

            fn field(&self, name: &str) -> ::core::option::Option<&dyn $crate::Reflect> {
                match name {
                    $(stringify!($field) => ::core::option::Option::Some(&self.$field),)+
                    _ => ::core::option::Option::None,
                }
            }

            fn field_mut(&mut self, name: &str) -> ::core::option::Option<&mut dyn $crate::Reflect> {
                match name {
                    $(stringify!($field) => ::core::option::Option::Some(&mut self.$field),)+
                    _ => ::core::option::Option::None,
                }
            }

            fn place(&self, name: &str) -> ::core::option::Option<usize> {
                [$(stringify!($field)),+].iter().position(|field| *field == name)
            }

            #[inline]
            fn bits(&self, path: &[usize]) -> ::core::option::Option<u64> {
                let (&place, rest) = path.split_first()?;
                let mut left = place;
                $(
                    if left == 0 {
                        return $crate::Reflect::bits(&self.$field, rest);
                    }
                    left -= 1;
                )+
                let _ = left;
                ::core::option::Option::None
            }

            #[inline]
            fn set_bits(&mut self, path: &[usize], bits: u64) -> bool {
                let ::core::option::Option::Some((&place, rest)) = path.split_first() else {
                    return false;
                };
                let mut left = place;
                $(
                    if left == 0 {
                        return $crate::Reflect::set_bits(&mut self.$field, rest, bits);
                    }
                    left -= 1;
                )+
                let _ = left;
                false
            }

            #[inline]
            fn at_leaf<C, L: $crate::private::LeafLoop<C>>(
                path: &[usize],
                get: impl ::core::ops::Fn(&C) -> &Self + ::core::marker::Copy,
                get_mut: impl ::core::ops::Fn(&mut C) -> &mut Self + ::core::marker::Copy,
                run: L,
            ) -> L::Out {
                if let ::core::option::Option::Some((&place, rest)) = path.split_first() {
                    let mut left = place;
                    $(
                        if left == 0 {
                            return $crate::private::at_leaf_of(
                                rest,
                                move |row| &get(row).$field,
                                move |row| &mut get_mut(row).$field,
                                run,
                            );
                        }
                        left -= 1;
                    )+
                    let _ = left;
                }
                run.run(|_| ::core::option::Option::None, |_, _| ::core::option::Option::None)
            }

            fn as_any(&self) -> &dyn ::std::any::Any {
                self
            }

            fn as_any_mut(&mut self) -> &mut dyn ::std::any::Any {
                self
            }
        }

        impl $crate::Describe for $name {
            $(const PERSISTENCE: $crate::Persistence = $crate::Persistence::$persist;)?

            fn type_info() -> $crate::TypeInfo {
                $crate::TypeInfo::new(
                    stringify!($name),
                    vec![$(
                        $crate::FieldInfo::new(stringify!($field), stringify!($ty))
                            $($(.$meta($($arg),*))*)?
                    ),+],
                )
            }
        }
    };
}

#[cfg(test)]
#[path = "reflect_tests.rs"]
mod tests;
