//! The shape of the mouse pointer over a window. The windowless core names the shapes; the window
//! backend shows them (`Window::set_cursor`).

/// What the mouse pointer looks like.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CursorShape {
    /// The system's arrow.
    #[default]
    Default,
    /// The hand over a link.
    Pointer,
    /// The text beam.
    Text,
    /// Four arrows: something is being moved.
    Move,
    /// Left and right arrows: a divider between two columns.
    ResizeColumn,
    /// Up and down arrows: a divider between two rows.
    ResizeRow,
    /// The barred circle: what is dragged cannot go there.
    NotAllowed,
}
