//! Components and type-erased columns.

use std::any::Any;

/// Data attachable to an entity. Implemented for every `Send + Sync + 'static` type.
pub trait Component: Send + Sync + 'static {}

impl<T: Send + Sync + 'static> Component for T {}

/// Column of a component with the operations that do not need to know its type.
#[doc(hidden)]
pub trait Column: Send + Sync {
    /// Removes a row without preserving order.
    fn swap_remove(&mut self, row: usize);
    /// Moves a row to another column of the same type; returns `false` on failure.
    fn move_row_to(&mut self, row: usize, dst: &mut dyn Column) -> bool;
    /// Empty column of the same type.
    fn new_empty(&self) -> Box<dyn Column>;
    /// Makes room for `rows` more rows.
    fn reserve(&mut self, rows: usize);
    /// Gives back the allocated room that rows do not use.
    fn release(&mut self);
    /// Name of the stored type.
    fn type_name(&self) -> &'static str;
    /// Size of one element, in bytes.
    fn element_size(&self) -> usize;
    /// Elements in use.
    fn rows(&self) -> usize;
    /// Elements the column has allocated room for.
    fn capacity(&self) -> usize;
    /// View as `Any`.
    fn as_any(&self) -> &dyn Any;
    /// Mutable view as `Any`.
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

impl<T: Component> Column for Vec<T> {
    fn swap_remove(&mut self, row: usize) {
        if row < self.len() {
            drop(Vec::swap_remove(self, row));
        }
    }

    fn move_row_to(&mut self, row: usize, dst: &mut dyn Column) -> bool {
        let Some(dst) = dst.as_any_mut().downcast_mut::<Self>() else {
            return false;
        };
        if row >= self.len() {
            return false;
        }
        dst.push(Vec::swap_remove(self, row));
        true
    }

    fn new_empty(&self) -> Box<dyn Column> {
        Box::new(Self::new())
    }

    fn reserve(&mut self, rows: usize) {
        Vec::reserve(self, rows);
    }

    fn release(&mut self) {
        self.shrink_to_fit();
    }

    fn type_name(&self) -> &'static str {
        std::any::type_name::<T>()
    }

    fn element_size(&self) -> usize {
        std::mem::size_of::<T>()
    }

    fn rows(&self) -> usize {
        self.len()
    }

    fn capacity(&self) -> usize {
        Vec::capacity(self)
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}
