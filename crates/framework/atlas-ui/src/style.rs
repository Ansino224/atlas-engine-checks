//! The style pass (slice UI-R3): turns the style input of a node (component, state flags,
//! variant, overrides) into [`StyleValues`] with `atlas-ui-style`.
//!
//! A node is resolved when its `STYLE` bit is set or when its resolved style was made under an
//! older context version. A theme, density or variant change only bumps the version of the
//! [`StyleContext`]: no bit is set and no node is touched until the next pass, which then
//! revalidates the *visible* nodes (a hidden subtree is skipped and revalidates when it is shown).
//! In the steady state a pass walks only the paths marked by `CHILDREN` and allocates nothing.

use atlas_ui_style::color::Rgba;
use atlas_ui_style::component::{resolve_flags, StateFlags, StyleValues};
use atlas_ui_style::theme::{ColorRole, Theme};
use atlas_ui_style::tokens::Density;
use atlas_ui_style::Component;

use crate::dirty::Dirty;
use crate::key::LocalKey;
use crate::kind::NodeKind;
use crate::tree::{StaleNode, UiNode, UiTree, NONE};

/// A named variant of a component style (`"alert"`); the name is hashed, so a variant is a
/// plain value and two surfaces agree on it without sharing a table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Variant(u64);

impl Variant {
    /// The variant with this name.
    #[must_use]
    pub fn named(name: &str) -> Self {
        Self(LocalKey::named(name).raw())
    }
}

/// Values a variant or a node replaces after the theme resolved the component.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StyleOverrides {
    /// Text and glyph colour.
    pub fg: Option<Rgba>,
    /// Fill colour.
    pub bg: Option<Rgba>,
    /// Edge colour.
    pub border: Option<Rgba>,
    /// Opacity of the whole node in percent.
    pub opacity_pct: Option<u8>,
    /// Text size in logical pixels; the line height becomes the font's own at that size.
    pub font_size: Option<u8>,
}

impl StyleOverrides {
    /// Overrides nothing.
    pub const NONE: Self = Self {
        fg: None,
        bg: None,
        border: None,
        opacity_pct: None,
        font_size: None,
    };

    fn apply(self, values: &mut StyleValues) {
        values.fg = self.fg.unwrap_or(values.fg);
        values.bg = self.bg.unwrap_or(values.bg);
        values.border = self.border.unwrap_or(values.border);
        values.opacity_pct = self.opacity_pct.unwrap_or(values.opacity_pct);
        if let Some(size) = self.font_size {
            values.font_size = size;
            values.line_height = 0;
        }
    }
}

/// The theme, the density and the variants of one surface, with a version that grows whenever
/// one of them changes.
#[derive(Debug)]
pub struct StyleContext {
    theme: Theme,
    density: Density,
    version: u64,
    variants: Vec<(Variant, StyleOverrides)>,
}

impl StyleContext {
    pub(crate) fn new() -> Self {
        Self {
            theme: Theme::dark(),
            density: Density::Compact,
            version: 1, // 0 is "never resolved"
            variants: Vec::new(),
        }
    }

    /// The active theme.
    #[must_use]
    pub fn theme(&self) -> &Theme {
        &self.theme
    }

    /// The active density.
    #[must_use]
    pub fn density(&self) -> Density {
        self.density
    }

    /// The version: grows on every change of theme, density or variants.
    #[must_use]
    pub fn version(&self) -> u64 {
        self.version
    }

    pub(crate) fn set_theme(&mut self, theme: Theme) {
        if self.theme != theme {
            self.theme = theme;
            self.version += 1;
        }
    }

    pub(crate) fn set_density(&mut self, density: Density) {
        if self.density != density {
            self.density = density;
            self.version += 1;
        }
    }

    pub(crate) fn define_variant(&mut self, variant: Variant, overrides: StyleOverrides) {
        match self.variants.binary_search_by_key(&variant, |(v, _)| *v) {
            Ok(at) => self.variants[at].1 = overrides,
            Err(at) => self.variants.insert(at, (variant, overrides)),
        }
        self.version += 1;
    }

    fn variant(&self, variant: Variant) -> Option<StyleOverrides> {
        self.variants
            .binary_search_by_key(&variant, |(v, _)| *v)
            .ok()
            .map(|at| self.variants[at].1)
    }

    /// The style of `component` in the state `flags` with what a variant and a node replace.
    #[must_use]
    pub fn resolve(
        &self,
        component: Component,
        flags: StateFlags,
        variant: Option<Variant>,
        overrides: Option<StyleOverrides>,
    ) -> StyleValues {
        let mut values = resolve_flags(component, flags, &self.theme, self.density);
        for over in [variant.and_then(|v| self.variant(v)), overrides] {
            if let Some(over) = over {
                over.apply(&mut values);
            }
        }
        values
    }

    #[cfg(test)]
    pub(crate) fn capacity(&self) -> usize {
        self.variants.capacity()
    }
}

/// What one style pass did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StylePassStats {
    /// Nodes whose style was resolved.
    pub resolved: u32,
    /// Nodes the walk looked at.
    pub visited: u32,
}

impl UiTree {
    /// Switches the theme. Nothing is marked and nothing is resolved until the next
    /// [`UiTree::style_pass`], which revalidates the visible nodes.
    pub fn set_theme(&mut self, theme: Theme) {
        self.ctx.set_theme(theme);
    }

    /// Switches the density, lazily like [`UiTree::set_theme`].
    pub fn set_density(&mut self, density: Density) {
        self.ctx.set_density(density);
    }

    /// Defines or replaces what a named variant overrides.
    pub fn define_variant(&mut self, variant: Variant, overrides: StyleOverrides) {
        self.ctx.define_variant(variant, overrides);
    }

    /// The version of the style context (theme, density, variants).
    #[must_use]
    pub fn theme_version(&self) -> u64 {
        self.ctx.version()
    }

    /// The style context of this surface.
    #[must_use]
    pub fn style_context(&self) -> &StyleContext {
        &self.ctx
    }

    #[cfg(test)]
    pub(crate) fn style_capacity(&self) -> usize {
        self.ctx.capacity()
    }

    fn resolve_node(&mut self, i: usize) {
        let mut flags = self.flags[i];
        let parent = self.parent[i];
        // What a disabled control holds (its title, its icon) is disabled with it.
        let held = parent != NONE && self.flags[parent as usize].contains(StateFlags::DISABLED);
        if held {
            flags = flags.with(StateFlags::DISABLED);
        }
        let (component, over) = (self.component[i], self.overrides[i]);
        let mut values = self.ctx.resolve(component, flags, self.variant[i], over);
        // An icon in a colour of its own is not as bright on a control that does nothing.
        if held && self.kind[i] == NodeKind::Image {
            values.fg = self.ctx.theme.color(ColorRole::TextDisabled);
        }
        // A ring round a scroll area is cut by what is around it and covered by what is in it: a
        // line at one edge. What it holds shows the focus (the selected row).
        if self.kind[i] == NodeKind::Scroll {
            values.focus_ring_width = 0;
        }
        self.style[i] = Some(values);
        self.style_version[i] = self.ctx.version;
        self.dirty[i] = self.dirty[i].without(Dirty::STYLE);
        self.touch(i);
    }

    /// Resolves the style of every visible node that needs it.
    ///
    /// After a theme, density or variant change every visible node is revalidated; otherwise
    /// only the nodes with the `STYLE` bit, found through the `CHILDREN` summaries. A node that
    /// was hidden during a switch is resolved, with its whole subtree, when it is shown. The
    /// `STYLE` bit is cleared on every node resolved; the other bits are left to their passes.
    pub fn style_pass(&mut self) -> StylePassStats {
        let mut stats = StylePassStats::default();
        let version = self.ctx.version;
        let full = version != self.last_pass_version;
        self.last_pass_version = version;
        if self.root == NONE {
            return stats;
        }
        let root = self.root as usize;
        let (mut node, mut force_root) = (root, NONE);
        loop {
            let mut descend = false;
            if self.visible[node] {
                stats.visited += 1;
                let stale = self.style_version[node] != version;
                if stale || self.dirty[node].contains(Dirty::STYLE) {
                    self.resolve_node(node);
                    stats.resolved += 1;
                }
                if stale && force_root == NONE && !full {
                    force_root = node as u32;
                }
                descend = full || force_root != NONE || self.dirty[node].contains(Dirty::CHILDREN);
            }
            let first = self.first_child[node];
            if descend && first != NONE {
                node = first as usize;
                continue;
            }
            // Leave this node: next sibling, or climb until there is one.
            loop {
                if node as u32 == force_root {
                    force_root = NONE;
                }
                if node == root {
                    return stats;
                }
                let next = self.next[node];
                if next != NONE {
                    node = next as usize;
                    break;
                }
                node = self.parent[node] as usize;
            }
        }
    }

    /// Sets the state flags of a node (from the input and focus routers). A change marks
    /// `STYLE` and `PAINT` on that node only (one of `DISABLED` on its children too, which take
    /// the disabled tone with it); the same flags again mark nothing.
    ///
    /// # Errors
    /// The handle is stale.
    pub fn set_flags(&mut self, node: UiNode, flags: StateFlags) -> Result<(), StaleNode> {
        let i = self.slot(node)?;
        if self.flags[i] != flags {
            let was = self.flags[i].contains(StateFlags::DISABLED);
            self.flags[i] = flags;
            self.mark(i, Dirty::STYLE.with(Dirty::PAINT));
            if was != flags.contains(StateFlags::DISABLED) {
                let mut child = self.first_child[i];
                while child != NONE {
                    self.mark(child as usize, Dirty::STYLE.with(Dirty::PAINT));
                    child = self.next[child as usize];
                }
            }
        }
        Ok(())
    }

    /// The state flags of a node.
    #[must_use]
    pub fn flags(&self, node: UiNode) -> Option<StateFlags> {
        self.slot(node).ok().map(|i| self.flags[i])
    }

    /// Shows or hides a node. A hidden subtree is skipped by the style pass; showing it again
    /// marks `LAYOUT`, `STYLE` and `PAINT` on it.
    ///
    /// # Errors
    /// The handle is stale.
    pub fn set_visible(&mut self, node: UiNode, visible: bool) -> Result<(), StaleNode> {
        let i = self.slot(node)?;
        if self.visible[i] != visible {
            self.visible[i] = visible;
            self.mark(i, Dirty::LAYOUT.with(Dirty::STYLE).with(Dirty::PAINT));
        }
        Ok(())
    }

    /// Whether a node is shown.
    #[must_use]
    pub fn is_visible(&self, node: UiNode) -> Option<bool> {
        self.slot(node).ok().map(|i| self.visible[i])
    }

    /// The resolved style of a node, `None` for a stale handle or before its first pass.
    #[must_use]
    pub fn style(&self, node: UiNode) -> Option<&StyleValues> {
        self.slot(node).ok().and_then(|i| self.style[i].as_ref())
    }
}
