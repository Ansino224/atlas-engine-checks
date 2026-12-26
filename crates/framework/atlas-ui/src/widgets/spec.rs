//! What a widget is as data: a [`Decl`] subtree plus, for the nodes that need them, router
//! properties, a layout style, a behaviour and the accessibility fields. [`Widget`] is built by
//! the functions of this module and composed with [`Widget::child`]; [`crate::widgets::Widgets`]
//! binds it to a reconciled tree.

use atlas_reflect::Value;
use atlas_ui_style::tokens::Density;

use crate::containers::SplitSpec;
use crate::input::NodeProps;
use crate::key::LocalKey;
use crate::layout::{Align, Axis, Container, LayoutStyle, Len};
use crate::Decl;

/// What a node is for assistive technology (the roles of the accessibility design, section 4.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// A plain label.
    Label,
    /// An icon (decorative unless it has a name).
    Icon,
    /// A push button.
    Button,
    /// A button that stays pressed.
    ToggleButton,
    /// A check box.
    Checkbox,
    /// A switch.
    Switch,
    /// One choice of a radio group.
    Radio,
    /// The group of radio choices.
    RadioGroup,
    /// The strip of tabs.
    TabList,
    /// One tab.
    Tab,
    /// A bar of menus.
    MenuBar,
    /// A list of menu items.
    Menu,
    /// One menu item.
    MenuItem,
    /// A menu item that is checked or not.
    MenuItemCheckbox,
    /// A line between groups.
    Separator,
    /// A value in a range, changed by the person.
    Slider,
    /// A value in a range, not changed by the person.
    ProgressBar,
    /// A scroll bar.
    ScrollBar,
    /// A tooltip.
    Tooltip,
    /// A divider between panes.
    Splitter,
    /// The header of a panel.
    PanelHeader,
    /// A field of editable text (also a password or number field: see `protected` and
    /// `range`).
    TextField,
}

/// The accessibility information of a node, as data; the platform bridge reads it later.
#[derive(Clone, Debug, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent states of the platform accessibility model, read one by one"
)]
pub struct Access {
    /// The role.
    pub role: Role,
    /// The localisation key of the name.
    pub name_key: String,
    /// Checked (checkbox, switch, radio, toggle, checked menu item); none when not checkable.
    pub checked: Option<bool>,
    /// Expanded (a menu title with its menu open, a submenu item); none when not expandable.
    pub expanded: Option<bool>,
    /// Selected (a tab).
    pub selected: Option<bool>,
    /// Not usable.
    pub disabled: bool,
    /// The value of a slider, progress bar or scroll bar.
    pub value: Option<f64>,
    /// The smallest and largest value.
    pub range: Option<[f64; 2]>,
    /// The text of a text field (none for a password field: it is `protected`).
    pub text: Option<String>,
    /// The selected byte range of a text field, start before end.
    pub text_selection: Option<[usize; 2]>,
    /// The text can be selected and copied but not changed.
    pub read_only: bool,
    /// The text is hidden (a password field).
    pub protected: bool,
    /// The value cannot be read (a number field holding text that is not a number).
    pub invalid: bool,
}

impl Access {
    /// A role and a name key, nothing else.
    #[must_use]
    pub fn new(role: Role, name_key: &str) -> Self {
        Self {
            role,
            name_key: name_key.to_owned(),
            checked: None,
            expanded: None,
            selected: None,
            disabled: false,
            value: None,
            range: None,
            text: None,
            text_selection: None,
            read_only: false,
            protected: false,
            invalid: false,
        }
    }
}

/// What the driver does with events on a node.
#[derive(Clone, Debug, PartialEq)]
pub enum Behavior {
    /// Nothing happens on input (a progress bar, a label): only the accessibility data.
    Static,
    /// A press is reported.
    Press,
    /// A press flips `checked`.
    Toggle,
    /// A press checks this choice and unchecks its siblings.
    Radio,
    /// The parent of radio choices: arrows move the choice.
    RadioGroup,
    /// The parent of tabs: arrows, `Home` and `End` move the selected tab.
    TabList {
        /// The tab selected when the strip is first bound; afterwards the view state decides.
        selected: usize,
    },
    /// A tab; its place among its siblings is its index.
    Tab,
    /// A button that opens the sibling popup with this key.
    MenuTitle {
        /// The local key of the popup among the siblings.
        popup: LocalKey,
    },
    /// A menu item; with `submenu` it opens that popup, a child of the item's menu.
    MenuItem {
        /// The local key of the submenu among the siblings.
        submenu: Option<LocalKey>,
        /// The character that jumps to the item.
        mnemonic: Option<char>,
    },
    /// The node the tooltip appears in.
    TooltipHost,
    /// An overlay that opens anchored to a node and closes on `Esc` or an outside press.
    Popup,
    /// A slider.
    Slider {
        /// The smallest value.
        min: f64,
        /// The largest value.
        max: f64,
        /// The step; the value is always `min` plus a whole number of steps.
        step: f64,
    },
    /// A scroll bar along an axis; its first child is the thumb.
    ScrollBar {
        /// The scroll axis.
        axis: Axis,
    },
    /// A divider of a split.
    SplitHandle {
        /// The split it belongs to.
        spec: SplitSpec,
        /// Its number among the dividers.
        divider: usize,
    },
    /// A text field: its input goes to the host as [`crate::widgets::FieldInput`]s.
    TextField,
}

/// Everything declared about one node of a widget beside its [`Decl`].
#[derive(Clone, Debug, Default)]
pub struct Entry {
    pub(crate) path: Vec<LocalKey>,
    pub(crate) props: Option<NodeProps>,
    pub(crate) layout: Option<LayoutStyle>,
    pub(crate) behavior: Option<Behavior>,
    pub(crate) access: Option<Access>,
    pub(crate) hidden: bool,
    pub(crate) tooltip: Option<String>,
    pub(crate) command: Option<(String, Value)>,
}

/// A widget: a declaration subtree and the entries of its nodes, by path from the widget root.
#[derive(Clone, Debug)]
pub struct Widget {
    /// The declaration of the root and everything under it.
    pub decl: Decl,
    pub(crate) entries: Vec<Entry>,
}

impl Widget {
    /// A widget with a declaration and no entries.
    #[must_use]
    pub fn new(decl: Decl) -> Self {
        Self {
            decl,
            entries: Vec::new(),
        }
    }

    /// The entry of the node at this path of names under the root (empty for the root).
    pub(crate) fn at(&mut self, path: &[&str]) -> &mut Entry {
        let keys: Vec<LocalKey> = path.iter().map(|n| LocalKey::named(n)).collect();
        if let Some(i) = self.entries.iter().position(|e| e.path == keys) {
            return &mut self.entries[i];
        }
        self.entries.push(Entry {
            path: keys,
            ..Entry::default()
        });
        let last = self.entries.len() - 1;
        &mut self.entries[last]
    }

    /// The layout the node at this path under the root declares (empty for the root), if it
    /// declares one (a host measures a widget it has not declared yet).
    #[must_use]
    pub fn layout_at(&self, path: &[LocalKey]) -> Option<&LayoutStyle> {
        let entry = self.entries.iter().find(|e| e.path == path)?;
        entry.layout.as_ref()
    }

    /// Sets the layout and the router properties of the child part with this name.
    pub(crate) fn part(&mut self, name: &str, layout: LayoutStyle, props: NodeProps) {
        let entry = self.at(&[name]);
        entry.layout = Some(layout);
        entry.props = Some(props);
    }

    /// The entry of the root.
    pub(crate) fn root(&mut self) -> &mut Entry {
        self.at(&[])
    }

    /// Adds a widget as the next child.
    #[must_use]
    pub fn child(mut self, widget: Widget) -> Self {
        let local = widget.decl.local;
        self.decl.children.push(widget.decl);
        for mut e in widget.entries {
            e.path.insert(0, local);
            self.entries.push(e);
        }
        self
    }

    /// Sets the layout style of the root (a host composes its own containers from widgets).
    #[must_use]
    pub fn with_layout(mut self, layout: LayoutStyle) -> Self {
        self.root().layout = Some(layout);
        self
    }

    /// Sets the router properties of the root.
    #[must_use]
    pub fn with_props(mut self, props: NodeProps) -> Self {
        let root = self.root();
        root.props = Some(match &root.command {
            Some((id, _)) => props.command(id.as_str()),
            None => props,
        });
        self
    }

    /// Sets the command (and arguments) the root requests when clicked or activated.
    #[must_use]
    pub fn with_command(mut self, id: &str, args: Value) -> Self {
        let root = self.root();
        root.props = Some(root.props.take().unwrap_or_default().command(id));
        root.command = Some((id.to_owned(), args));
        self
    }

    /// Sets the accessibility fields of the root (its `selected` and `checked` set the
    /// `SELECTED` flag when bound).
    #[must_use]
    pub fn with_access(mut self, access: Access) -> Self {
        self.root().access = Some(access);
        self
    }

    /// Adds widgets in order.
    #[must_use]
    pub fn children(self, widgets: impl IntoIterator<Item = Widget>) -> Self {
        widgets.into_iter().fold(self, Self::child)
    }

    /// The entries as `(path, behaviour)` pairs (for tests and tools).
    #[must_use]
    pub fn behaviors(&self) -> Vec<(&[LocalKey], &Behavior)> {
        self.entries
            .iter()
            .filter_map(|e| e.behavior.as_ref().map(|b| (e.path.as_slice(), b)))
            .collect()
    }
}

/// The sizes widgets use, from the density table of the style crate (one place for the numbers).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    /// The height of a button, field or other control, and the smallest hit size.
    pub control: f32,
    /// The height of a menu row.
    pub row: f32,
    /// The width of a scroll bar and the size of a check box or switch knob.
    pub bar: f32,
    /// The spacing between neighbours.
    pub gap: f32,
}

impl Metrics {
    /// The metrics of a density.
    #[must_use]
    pub fn new(density: Density) -> Self {
        let step = f32::from(density.space_shift());
        Self {
            control: f32::from(density.control_height()),
            row: f32::from(density.row_height()),
            bar: 8.0 + 4.0 * step, // fixed: 8, 12 or 16 px, a thin bar that grows with the density
            gap: 4.0 + 2.0 * step, // fixed: 4, 6 or 8 px between neighbours
        }
    }
}

impl Default for Metrics {
    fn default() -> Self {
        Self::new(Density::Compact)
    }
}

/// A stack along `axis` with a gap and a cross-axis alignment.
pub(crate) fn stack(axis: Axis, gap: f32, align: Align) -> LayoutStyle {
    let mut style = match axis {
        Axis::Row => LayoutStyle::row(),
        Axis::Column => LayoutStyle::column(),
    };
    if let Container::Stack(s) = &mut style.container {
        s.gap = Len::Px(gap);
        s.align = align;
    }
    style
}

/// A fixed size that never shrinks.
pub(crate) fn fixed(mut style: LayoutStyle, w: f32, h: f32) -> LayoutStyle {
    style.width = Len::Px(w);
    style.height = Len::Px(h);
    style.shrink = 0.0;
    style
}
