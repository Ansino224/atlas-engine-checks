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

    /// Stores each component in column `map[i]`.
    #[doc(hidden)]
    fn write(self, columns: &mut [Box<dyn Column>], map: &[usize]);
}

fn push_to<T: Component>(columns: &mut [Box<dyn Column>], index: usize, value: T) {
    if let Some(vec) = columns
        .get_mut(index)
        .and_then(|c| c.as_any_mut().downcast_mut::<Vec<T>>())
    {
        vec.push(value);
    }
}

macro_rules! impl_bundle {
    ($($t:ident $i:tt),+) => {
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

            fn write(self, columns: &mut [Box<dyn Column>], map: &[usize]) {
                $(push_to(columns, map[$i], self.$i);)+
            }
        }
    };
}

impl_bundle!(A 0);
impl_bundle!(A 0, B 1);
impl_bundle!(A 0, B 1, C 2);
impl_bundle!(A 0, B 1, C 2, D 3);
impl_bundle!(A 0, B 1, C 2, D 3, E 4);
impl_bundle!(A 0, B 1, C 2, D 3, E 4, F 5);
impl_bundle!(A 0, B 1, C 2, D 3, E 4, F 5, G 6);
impl_bundle!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7);
