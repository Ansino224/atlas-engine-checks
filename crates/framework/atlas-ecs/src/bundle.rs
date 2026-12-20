//! Sets of components that are created together.

use std::any::TypeId;

use crate::component::{Column, Component};

/// Set of components an entity is created with (tuples of up to 8).
pub trait Bundle: Sized {
    /// Types of the components, in tuple order.
    fn type_ids() -> Vec<TypeId>;

    /// Names of the component types, in tuple order (for error messages).
    fn type_names() -> Vec<&'static str>;

    #[doc(hidden)]
    fn empty_columns() -> Vec<(TypeId, Box<dyn Column>)>;

    /// Adds one row per bundle: component `i` goes to column `map[i]`. The columns are found once
    /// for the whole run. `None`, with nothing written, if one of them is missing.
    #[doc(hidden)]
    fn write_run(
        run: impl Iterator<Item = Self>,
        columns: &mut [Box<dyn Column>],
        map: &[usize],
    ) -> Option<()>;
}

macro_rules! impl_bundle {
    ($n:literal; $($t:ident $i:tt),+) => {
        impl<$($t: Component),+> Bundle for ($($t,)+) {
            fn type_ids() -> Vec<TypeId> {
                vec![$(TypeId::of::<$t>()),+]
            }

            fn type_names() -> Vec<&'static str> {
                vec![$(std::any::type_name::<$t>()),+]
            }

            fn empty_columns() -> Vec<(TypeId, Box<dyn Column>)> {
                vec![$((TypeId::of::<$t>(), Box::new(Vec::<$t>::new()) as Box<dyn Column>)),+]
            }

            fn write_run(
                run: impl Iterator<Item = Self>,
                columns: &mut [Box<dyn Column>],
                map: &[usize],
            ) -> Option<()> {
                let picked: [&mut Box<dyn Column>; $n] =
                    columns.get_disjoint_mut([$(*map.get($i)?),+]).ok()?;
                let mut picked = picked.into_iter();
                let columns =
                    ($(picked.next()?.as_any_mut().downcast_mut::<Vec<$t>>()?,)+);
                for bundle in run {
                    $(columns.$i.push(bundle.$i);)+
                }
                Some(())
            }
        }
    };
}

impl_bundle!(1; A 0);
impl_bundle!(2; A 0, B 1);
impl_bundle!(3; A 0, B 1, C 2);
impl_bundle!(4; A 0, B 1, C 2, D 3);
impl_bundle!(5; A 0, B 1, C 2, D 3, E 4);
impl_bundle!(6; A 0, B 1, C 2, D 3, E 4, F 5);
impl_bundle!(7; A 0, B 1, C 2, D 3, E 4, F 5, G 6);
impl_bundle!(8; A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7);
