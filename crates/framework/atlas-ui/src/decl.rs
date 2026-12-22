//! What a frame declares: plain data, built with a small chain of methods, that the reconcile
//! step diffs against the retained tree by key.

use atlas_ui_style::Component;

use crate::key::LocalKey;
use crate::kind::NodeKind;
use crate::style::{StyleOverrides, Variant};

/// One declared node and its children, in order.
#[derive(Clone, Debug, PartialEq)]
pub struct Decl {
    /// The key among the siblings; unique inside one parent.
    pub local: LocalKey,
    /// What the node is.
    pub kind: NodeKind,
    /// The style component; the default of the kind when `None`.
    pub component: Option<Component>,
    /// The text the node shows (labels, buttons, inputs).
    pub text: String,
    /// The named variant of the style, if any.
    pub variant: Option<Variant>,
    /// Per-node style overrides, if any.
    pub overrides: Option<StyleOverrides>,
    /// Keep the view state of this node after it disappears (the panel saves it).
    pub persistent: bool,
    /// A window onto what the host draws **below** the interface (a 3D view): the paint pass
    /// clears the node's box to transparent where the node paints, and clips its children to
    /// that box, so its children (the view's own marks) blend over the picture and never leave
    /// it, and every overlay (popups, tooltips) still paints above.
    pub see_through: bool,
    /// The node keeps its identity wherever it is declared ([`Decl::anchored`]).
    pub anchored: bool,
    /// The children in display order.
    pub children: Vec<Decl>,
}

impl Decl {
    /// A node with this key and kind and nothing else.
    #[must_use]
    pub fn new(local: LocalKey, kind: NodeKind) -> Self {
        Self {
            local,
            kind,
            component: None,
            text: String::new(),
            variant: None,
            overrides: None,
            persistent: false,
            see_through: false,
            anchored: false,
            children: Vec::new(),
        }
    }

    /// A node keyed by a name.
    #[must_use]
    pub fn named(name: &str, kind: NodeKind) -> Self {
        Self::new(LocalKey::named(name), kind)
    }

    /// Sets the text.
    #[must_use]
    pub fn text(mut self, text: impl Into<String>) -> Self {
        self.text = text.into();
        self
    }

    /// Names the style component.
    #[must_use]
    pub fn component(mut self, component: Component) -> Self {
        self.component = Some(component);
        self
    }

    /// Names the style variant.
    #[must_use]
    pub fn variant(mut self, variant: Variant) -> Self {
        self.variant = Some(variant);
        self
    }

    /// Sets per-node style overrides.
    #[must_use]
    pub fn overrides(mut self, overrides: StyleOverrides) -> Self {
        self.overrides = Some(overrides);
        self
    }

    /// Keeps the view state after the node disappears.
    #[must_use]
    pub fn persistent(mut self) -> Self {
        self.persistent = true;
        self
    }

    /// Makes the node a window onto what the host draws below the interface
    /// ([`Decl::see_through`](Self#structfield.see_through)).
    #[must_use]
    pub fn see_through(mut self) -> Self {
        self.see_through = true;
        self
    }

    /// Makes the node keep its identity wherever it is declared: its key is its own local key and
    /// kind, not its path, so a panel that moves to another stack keeps its nodes, their view
    /// state, the focus and the text being typed. Its local key is unique in the whole tree.
    #[must_use]
    pub fn anchored(mut self) -> Self {
        self.anchored = true;
        self
    }

    /// Adds one child.
    #[must_use]
    pub fn child(mut self, child: Decl) -> Self {
        self.children.push(child);
        self
    }

    /// Adds children in order.
    #[must_use]
    pub fn children(mut self, children: impl IntoIterator<Item = Decl>) -> Self {
        self.children.extend(children);
        self
    }
}
