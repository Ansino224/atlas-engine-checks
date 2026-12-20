//! The `UiScreen` component: an entity shows a game interface document (a screen or a HUD) over
//! the view while `visible` is true. The document is an `.atl` file of the project
//! (`atlas-ui-runtime`); a script shows or hides the screen by the name the document gives it.
//!
//! In a scene document it is a struct, for example
//! `UiScreen: { document: "ui/hud.atl", visible: true }`.

/// A game interface screen shown by its entity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiScreen {
    /// The project path of the interface document.
    pub document: String,
    /// Whether the screen is drawn and its buttons take input.
    pub visible: bool,
}
atlas_reflect::reflect!(UiScreen: Persisted {
    document: String,
    visible: bool [default(true)]
});

impl Default for UiScreen {
    /// No document, visible.
    fn default() -> Self {
        Self {
            document: String::new(),
            visible: true,
        }
    }
}
