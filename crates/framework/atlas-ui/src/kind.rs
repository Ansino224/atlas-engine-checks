//! The closed set of node kinds. A kind names what a node is; its behaviour (measure, event,
//! paint, access) comes in later slices, so for now a kind carries its stable name and the style
//! component a node of that kind uses unless the declaration names another.

use atlas_core::{err, Result};
use atlas_ui_style::Component;

use crate::errors::UNKNOWN_WIDGET_KIND;

macro_rules! kinds {
    ($($variant:ident = $tag:literal, $name:literal, $component:ident;)+) => {
        /// What a node is.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        #[repr(u8)]
        pub enum NodeKind {
            $(#[doc = concat!("`", $name, "`")] $variant = $tag,)+
        }

        impl NodeKind {
            /// Every kind in catalogue order.
            pub const ALL: [Self; [$($tag),+].len()] = [$(Self::$variant,)+];

            /// The stable name used in documents.
            #[must_use]
            pub const fn name(self) -> &'static str {
                match self { $(Self::$variant => $name,)+ }
            }

            /// The style component of a node of this kind unless the declaration names one.
            #[must_use]
            pub const fn default_component(self) -> Component {
                match self { $(Self::$variant => Component::$component,)+ }
            }

            /// The kind with this name.
            #[must_use]
            pub fn from_name(name: &str) -> Option<Self> {
                match name { $($name => Some(Self::$variant),)+ _ => None }
            }
        }
    };
}

// The tag is part of every widget key: changing a tag changes every key of that kind, so tags
// are never reused or renumbered.
kinds! {
    Panel = 1, "panel", Panel;
    Container = 2, "container", Panel;
    Label = 3, "label", SectionLabel;
    RichText = 4, "rich_text", SectionLabel;
    Image = 5, "image", Panel;
    Button = 6, "button", ButtonSecondary;
    TextInput = 7, "text_input", TextField;
    Scroll = 8, "scroll", Panel;
    List = 9, "list", Panel;
    Tree = 10, "tree", Panel;
    Table = 11, "table", Panel;
    Split = 12, "split", Splitter;
    TabGroup = 13, "tab_group", Tab;
    Popup = 14, "popup", Popover;
    Tooltip = 15, "tooltip", Tooltip;
    Canvas = 16, "canvas", CurveFrame;
    ViewportEmbed = 17, "viewport_embed", Panel;
    GraphCanvas = 18, "graph_canvas", Panel;
}

impl NodeKind {
    /// The byte that stands for this kind in a widget key.
    #[must_use]
    pub const fn tag(self) -> u8 {
        self as u8
    }

    /// The kind with this name, or the error `ATL-UI-0001`.
    ///
    /// # Errors
    /// The name is not a node kind.
    pub fn parse(name: &str) -> Result<Self> {
        Self::from_name(name).ok_or_else(|| err!(UNKNOWN_WIDGET_KIND, name = name))
    }
}
