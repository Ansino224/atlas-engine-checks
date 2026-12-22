//! The interface document: one `.atl` file (header `//! atlas ui 1`) per screen or HUD, read and
//! checked at the boundary. Every refusal is `ATL-UIR-0001` with the place in the document
//! (`elements[0].children[1].kind`), so a typo never passes silently.
//!
//! ```text
//! { name: "hud", reference: [1280, 720],
//!   safe_area: { left: 16, top: 16, right: 16, bottom: 16 },
//!   theme: { base: "dark", colors: { accent: "#e0a020" }, font: "fonts/ui.ttf", size: 14 },
//!   elements: [
//!     { kind: "panel", key: "status", anchor: { left: 0, top: 0 }, width: 280, height: 80,
//!       direction: "column", gap: 4, padding: 8, children: [
//!         { kind: "bar", key: "progress", width: 256, height: 12, color: "#d03030",
//!           bind: { entity: "ent_meter1", component: "Meter", field: "current", max: "max" } },
//!         { kind: "label", key: "score", format: "Score {}", bind: { resource: "Score", field: "points" } } ] },
//!     { kind: "button", key: "pause", text: "Pause", size: 18, anchor: { right: 0, top: 0 }, event: "pause" } ] }
//! ```
//!
//! Game values (optional, GS-1b): a label or a bar binds a value of the run by its name,
//! `bind: { value: "course.clock" }`, and a bar's `max` is a number or another value's name
//! (`max: "course.length"`); a name is 1 to 64 ASCII letters, digits, `_` and `.`.
//!
//! Focus (all optional, GUI1-2): a button takes focus unless `focusable: false`, any other
//! element when `focusable: true`; `nav_up`, `nav_down`, `nav_left` and `nav_right` name the
//! element a move goes to instead of the nearest one, by its key path in the same document
//! (`"card/start"`); a document with `modal: true` keeps focus inside itself while it is the
//! top shown modal screen, and `first_focus` names where focus starts.
//!
//! Lists and scroll (all optional, GUI1-3): a `scroll` is a panel whose children scroll; a
//! `list` draws its `template` once per item of a bound list field ([`crate::list`]).

use std::fmt::Display;

use atlas_core::{err, AtlasError, Result};
use atlas_format::Limits;
use atlas_reflect::Value;
use atlas_ui::layout::SafeArea;
use atlas_ui_style::{ColorRole, Rgba, ThemeKind};

use crate::errors::DOCUMENT_INVALID;
use crate::theme::GameTheme;

/// The header type of an interface document.
pub const DOC_TYPE: &str = "ui"; // fixed: the document type of the `.atl` header
/// The version of interface documents this build reads (`//! atlas ui 1`); a newer file is
/// refused.
pub const DOC_VERSION: u32 = 1; // fixed: the document schema; a change is a format upgrade
/// The prefix of the command of a button that raises a named event.
pub const EVENT_PREFIX: &str = "ui:"; // fixed: keeps events apart from the project's input actions
/// How deep elements may nest.
const MAX_DEPTH: usize = 16; // fixed: far deeper than a screen needs, bounds the reader's recursion
/// The longest key, name or command.
const MAX_NAME: usize = 64; // fixed: names are identifiers, not text

/// The kind of an element.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ElementKind {
    /// A box that holds other elements in a row or a column.
    Panel,
    /// Text, fixed or bound.
    Label,
    /// A picture of the project.
    Image,
    /// A button that raises an input action or an event.
    Button,
    /// A progress bar, bound to a value and its maximum.
    Bar,
    /// One row per item of a bound list field, drawn from its template; only the rows that
    /// show are declared.
    List,
    /// A panel whose children scroll.
    Scroll,
}

impl ElementKind {
    const NAMES: [(&'static str, Self); 7] = [
        ("panel", Self::Panel),
        ("label", Self::Label),
        ("image", Self::Image),
        ("button", Self::Button),
        ("bar", Self::Bar),
        ("list", Self::List),
        ("scroll", Self::Scroll),
    ]; // fixed: the element kinds of v0 and GUI1-3

    fn from_name(name: &str) -> Option<Self> {
        Self::NAMES
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, k)| *k)
    }

    /// The name in documents.
    #[must_use]
    pub fn name(self) -> &'static str {
        Self::NAMES
            .iter()
            .find(|(_, k)| *k == self)
            .map_or("panel", |(n, _)| n)
    }
}

/// What a button raises when it is clicked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Press {
    /// An input action of the project, pressed for one tick.
    Action(String),
    /// A named event, read by scripts with `ui_event("name")`.
    Event(String),
}

impl Press {
    /// The command the click gives the run: the action's name, or `ui:` and the event's.
    #[must_use]
    pub fn command(&self) -> String {
        match self {
            Self::Action(name) => name.clone(),
            Self::Event(name) => format!("{EVENT_PREFIX}{name}"),
        }
    }
}

/// Between a command and the key of the list row it was pressed in (`ui:use#alpha`).
pub const ROW_SEPARATOR: char = '#'; // fixed: part of the command text runs record

/// The command of a press in the list row keyed `key`: the command, `#` and the key.
#[must_use]
pub fn row_command(command: &str, key: &str) -> String {
    format!("{command}{ROW_SEPARATOR}{key}")
}

/// A command and the key of the row it names, if any (`ui:use#alpha` gives `ui:use` and
/// `alpha`). Event and action names never hold `#`, so the first one splits.
#[must_use]
pub fn split_row_command(command: &str) -> (&str, Option<&str>) {
    match command.split_once(ROW_SEPARATOR) {
        Some((command, key)) => (command, Some(key)),
        None => (command, None),
    }
}

/// Where a binding reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BindSource {
    /// A resource the project registers for the interface, by its reflected name.
    Resource(String),
    /// A component of an entity of the scene.
    Component {
        /// The scene id of the entity.
        entity: String,
        /// The reflected name of the component.
        component: String,
    },
    /// The item of the list row the element is drawn in (a binding inside a list template).
    Row,
    /// A game value of the run by its name (`bind: { value: "course.clock" }`, GS-1b): a
    /// number or a flag a script sets, read through [`crate::UiSources::values`]. Only a label
    /// or a bar binds one; its [`BindSpec::field`] is empty.
    Value(String),
}

/// The maximum of a bar.
#[derive(Clone, Debug, PartialEq)]
pub enum BindMax {
    /// Another field of the same source; for a [`BindSource::Value`] binding, the name of
    /// another game value.
    Field(String),
    /// A fixed number.
    Value(f64),
}

/// A binding: a value read from the world once per tick.
#[derive(Clone, Debug, PartialEq)]
pub struct BindSpec {
    /// The source.
    pub source: BindSource,
    /// The field path inside it, segments joined by dots (`stats.progress`); empty for a
    /// [`BindSource::Value`] binding.
    pub field: String,
    /// The maximum of a bar (the bar shows `field / max`).
    pub max: Option<BindMax>,
}

/// Where an element is pinned in its parent, in reference pixels; `None` is not pinned to that
/// side. A pinned element is out of the flow of its parent.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AnchorSpec {
    /// From the left side.
    pub left: Option<f32>,
    /// From the right side.
    pub right: Option<f32>,
    /// From the top.
    pub top: Option<f32>,
    /// From the bottom.
    pub bottom: Option<f32>,
}

/// The layout of an element, in reference pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ElementLayout {
    /// Pinned to the sides of the parent.
    pub anchor: Option<AnchorSpec>,
    /// Width, `None` for the content's.
    pub width: Option<f32>,
    /// Height, `None` for the content's.
    pub height: Option<f32>,
    /// Children side by side (a row) instead of one under another.
    pub row: bool,
    /// Room between children.
    pub gap: f32,
    /// Room inside the edges.
    pub padding: f32,
    /// Share of the free room of the parent.
    pub grow: f32,
}

/// One element of a document.
#[derive(Clone, Debug, PartialEq)]
pub struct Element {
    /// Unique among its siblings; the stable identity of the element.
    pub key: String,
    /// What it is.
    pub kind: ElementKind,
    /// The fixed text of a label or a button.
    pub text: String,
    /// The text of a bound label, with `{}` where the value goes.
    pub format: Option<String>,
    /// The value it shows.
    pub bind: Option<BindSpec>,
    /// What a button raises.
    pub press: Option<Press>,
    /// The picture of an image, by name.
    pub image: Option<String>,
    /// Its layout.
    pub layout: ElementLayout,
    /// The fill of a panel, button or bar, or the text colour of a label.
    pub color: Option<Rgba>,
    /// The text size of a label or a button, in reference pixels (the theme's without one).
    pub size: Option<u8>,
    /// Whether it takes focus; `None` for its kind's default (a button does, the rest not).
    pub focusable: Option<bool>,
    /// The elements focus moves to from it, instead of the nearest in that direction.
    pub nav: ElementNav,
    /// The elements of a panel or a scroll.
    pub children: Vec<Element>,
    /// The element each row of a list is drawn from.
    pub template: Option<Box<Element>>,
    /// The item field that keys the rows of a list (`None`: the index).
    pub row_key: Option<String>,
    /// The height of a list row in reference pixels (`None`: [`ROW_HEIGHT`]).
    pub row_height: Option<f32>,
}

/// The height of a list row without `row_height`, in reference pixels.
pub const ROW_HEIGHT: f32 = 24.0; // fixed: one line of text at the theme's size with its padding

/// The explicit neighbours of an element: key paths in its document (`"card/start"`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ElementNav {
    /// Where a move up goes.
    pub up: Option<String>,
    /// Where a move down goes.
    pub down: Option<String>,
    /// Where a move left goes.
    pub left: Option<String>,
    /// Where a move right goes.
    pub right: Option<String>,
}

impl ElementNav {
    /// The four neighbours with their field names, up, down, left, right.
    #[must_use]
    pub fn sides(&self) -> [(&'static str, Option<&str>); 4] {
        [
            ("nav_up", self.up.as_deref()),
            ("nav_down", self.down.as_deref()),
            ("nav_left", self.left.as_deref()),
            ("nav_right", self.right.as_deref()),
        ]
    }
}

/// A screen or a HUD.
#[derive(Clone, Debug, PartialEq)]
pub struct UiDocument {
    /// The name scripts show and hide it by.
    pub name: String,
    /// The window size it is designed for; it scales to the window by the smaller ratio.
    pub reference: [f32; 2],
    /// Room kept clear at the sides, in reference pixels.
    pub safe_area: SafeArea,
    /// Its theme, apart from the Studio's.
    pub theme: GameTheme,
    /// While it is the top shown modal screen, focus stays inside it.
    pub modal: bool,
    /// The key path of the element focus starts at (the first focusable one without it).
    pub first_focus: Option<String>,
    /// The top elements.
    pub elements: Vec<Element>,
}

impl UiDocument {
    /// How many elements of `kind` it has, at every depth (a list template counts once).
    #[must_use]
    pub fn count(&self, kind: ElementKind) -> usize {
        fn walk(list: &[Element], kind: ElementKind) -> usize {
            list.iter()
                .map(|e| {
                    let template = e.template.as_deref().map(std::slice::from_ref);
                    usize::from(e.kind == kind)
                        + walk(&e.children, kind)
                        + walk(template.unwrap_or_default(), kind)
                })
                .sum()
        }
        walk(&self.elements, kind)
    }

    /// The element at a key path (`["status", "progress"]`).
    #[must_use]
    pub fn element(&self, path: &[&str]) -> Option<&Element> {
        let (first, rest) = path.split_first()?;
        let mut at = self.elements.iter().find(|e| e.key == *first)?;
        for key in rest {
            at = at.children.iter().find(|e| e.key == *key)?;
        }
        Some(at)
    }
}

/// Reads the interface document `text` of the project file `file`.
///
/// # Errors
/// The errors of `atlas_format::parse` (`ATL-FORMAT-0007` for a version newer than
/// [`DOC_VERSION`]); `ATL-UIR-0001` for a document of another type or one that does not follow
/// the format (an unknown field or kind, a duplicate key, a negative size, a colour that is not
/// `#rrggbb` or `#rrggbbaa`, a field the kind does not take).
pub fn parse_document(file: &str, text: &str) -> Result<UiDocument> {
    let document = atlas_format::parse(file, text, &Limits::default())?;
    document.expect_version(file, DOC_VERSION)?;
    let r = Reader { file };
    if document.header.doc_type != DOC_TYPE {
        return Err(r.fail(
            "header",
            format!(
                "the header type is `{}`, not `{DOC_TYPE}`",
                document.header.doc_type
            ),
        ));
    }
    let doc = r.document(&document.value)?;
    r.targets(&doc)?;
    Ok(doc)
}

/// The element at the joined key path `path` (`"card/start"`).
fn at_path<'d>(doc: &'d UiDocument, path: &str) -> Option<&'d Element> {
    doc.element(&path.split('/').collect::<Vec<_>>())
}

/// The fields of an element.
const ELEMENT_FIELDS: [&str; 26] = [
    "kind",
    "key",
    "text",
    "format",
    "bind",
    "action",
    "event",
    "image",
    "anchor",
    "width",
    "height",
    "direction",
    "gap",
    "padding",
    "grow",
    "color",
    "size",
    "focusable",
    "nav_up",
    "nav_down",
    "nav_left",
    "nav_right",
    "children",
    "template",
    "row_key",
    "row_height",
]; // fixed: the fields of an element

pub(crate) struct Reader<'a> {
    file: &'a str,
}

type Fields<'v> = &'v [(String, Value)];

impl Reader<'_> {
    pub(crate) fn fail(&self, at: &str, reason: impl Display) -> AtlasError {
        err!(DOCUMENT_INVALID, file = self.file, at = at, reason = reason)
    }

    /// The fields of a struct, each one of `allowed`.
    pub(crate) fn fields<'v>(
        &self,
        value: &'v Value,
        at: &str,
        allowed: &[&str],
    ) -> Result<Fields<'v>> {
        let Value::Struct(fields) = value else {
            return Err(self.fail(at, "a `{ ... }` struct is expected"));
        };
        if let Some((name, _)) = fields.iter().find(|(n, _)| !allowed.contains(&n.as_str())) {
            return Err(self.fail(
                &join(at, name),
                format!("unknown field; the fields are {}", allowed.join(", ")),
            ));
        }
        Ok(fields)
    }

    pub(crate) fn number(&self, value: &Value, at: &str) -> Result<f64> {
        let n = match value {
            Value::Int(i) => *i as f64,
            Value::UInt(u) => *u as f64,
            Value::Float(f) => *f,
            _ => return Err(self.fail(at, "a number is expected")),
        };
        if n.is_finite() {
            Ok(n)
        } else {
            Err(self.fail(at, "the number is not finite"))
        }
    }

    /// A length: zero or more, within `f32`.
    pub(crate) fn length(&self, value: &Value, at: &str) -> Result<f32> {
        let n = self.number(value, at)?;
        if !(0.0..=1.0e6).contains(&n) {
            return Err(self.fail(at, "a length is zero or more, up to a million"));
        }
        Ok(n as f32)
    }

    /// A text size: a whole number of pixels from 1 to 255.
    fn text_size(&self, value: &Value, at: &str) -> Result<u8> {
        let n = self.number(value, at)?;
        if n.fract() != 0.0 || !(1.0..=255.0).contains(&n) {
            return Err(self.fail(at, "a text size is a whole number from 1 to 255"));
        }
        Ok(n as u8)
    }

    fn flag(&self, value: &Value, at: &str) -> Result<bool> {
        match value {
            Value::Bool(b) => Ok(*b),
            _ => Err(self.fail(at, "`true` or `false` is expected")),
        }
    }

    pub(crate) fn text<'v>(&self, value: &'v Value, at: &str) -> Result<&'v str> {
        match value {
            Value::Str(s) => Ok(s),
            _ => Err(self.fail(at, "a quoted text is expected")),
        }
    }

    /// A name: 1 to 64 lowercase letters, digits, `_`, `-` or `.`.
    pub(crate) fn name(&self, value: &Value, at: &str) -> Result<String> {
        let s = self.text(value, at)?;
        let plain = s.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-' | b'.')
        });
        if s.is_empty() || s.len() > MAX_NAME || !plain {
            return Err(self.fail(
                at,
                "a name is 1 to 64 lowercase letters, digits, `_`, `-` or `.`",
            ));
        }
        Ok(s.to_owned())
    }

    /// A key path: names joined by `/` (`"card/start"`).
    fn key_path(&self, value: &Value, at: &str) -> Result<String> {
        let s = self.text(value, at)?;
        for part in s.split('/') {
            self.name(&Value::Str(part.to_owned()), at)
                .map_err(|_| self.fail(at, "a key path is element keys joined by `/`"))?;
        }
        Ok(s.to_owned())
    }

    /// Refuses a neighbour or a first focus that names no element of the document.
    fn targets(&self, doc: &UiDocument) -> Result<()> {
        if let Some(path) = &doc.first_focus {
            if at_path(doc, path).is_none() {
                return Err(self.fail(
                    "first_focus",
                    format!("no element has the key path `{path}`"),
                ));
            }
        }
        self.targets_in(doc, &doc.elements, "elements")
    }

    fn targets_in(&self, doc: &UiDocument, list: &[Element], at: &str) -> Result<()> {
        for (i, e) in list.iter().enumerate() {
            let at = format!("{at}[{i}]");
            for (field, target) in e.nav.sides() {
                if let Some(path) = target.filter(|p| at_path(doc, p).is_none()) {
                    return Err(self.fail(
                        &join(&at, field),
                        format!("no element has the key path `{path}`"),
                    ));
                }
            }
            self.targets_in(doc, &e.children, &join(&at, "children"))?;
            if let Some(t) = &e.template {
                self.targets_in(doc, std::slice::from_ref(t), &join(&at, "template"))?;
            }
        }
        Ok(())
    }

    fn color(&self, value: &Value, at: &str) -> Result<Rgba> {
        let s = self.text(value, at)?;
        Rgba::parse_hex(s).ok_or_else(|| self.fail(at, "a colour is `#rrggbb` or `#rrggbbaa`"))
    }

    fn document(&self, value: &Value) -> Result<UiDocument> {
        let fields = self.fields(
            value,
            "",
            &[
                "name",
                "reference",
                "safe_area",
                "theme",
                "modal",
                "first_focus",
                "elements",
            ],
        )?;
        let get = |name: &str| fields.iter().find(|(n, _)| n == name).map(|(_, v)| v);
        let need = |name: &str| get(name).ok_or_else(|| self.fail(name, "the field is missing"));
        let name = self.name(need("name")?, "name")?;
        let reference = match need("reference")? {
            Value::List(items) if items.len() == 2 => {
                let w = self.length(&items[0], "reference[0]")?;
                let h = self.length(&items[1], "reference[1]")?;
                if w < 1.0 || h < 1.0 {
                    return Err(self.fail("reference", "the reference size is at least 1 by 1"));
                }
                [w, h]
            }
            _ => return Err(self.fail("reference", "a `[width, height]` pair is expected")),
        };
        let safe_area = match get("safe_area") {
            Some(v) => self.safe_area(v)?,
            None => SafeArea::default(),
        };
        let theme = match get("theme") {
            Some(v) => self.theme(v)?,
            None => GameTheme::default(),
        };
        let modal = match get("modal") {
            Some(v) => self.flag(v, "modal")?,
            None => false,
        };
        let first_focus = get("first_focus")
            .map(|v| self.key_path(v, "first_focus"))
            .transpose()?;
        let elements = self.list(need("elements")?, "elements", 0, false)?;
        Ok(UiDocument {
            name,
            reference,
            safe_area,
            theme,
            modal,
            first_focus,
            elements,
        })
    }

    fn safe_area(&self, value: &Value) -> Result<SafeArea> {
        let fields = self.fields(value, "safe_area", &["left", "top", "right", "bottom"])?;
        let mut area = SafeArea::default();
        for (name, v) in fields {
            let len = self.length(v, &join("safe_area", name))?;
            match name.as_str() {
                "left" => area.start = len,
                "right" => area.end = len,
                "top" => area.top = len,
                _ => area.bottom = len,
            }
        }
        Ok(area)
    }

    fn theme(&self, value: &Value) -> Result<GameTheme> {
        let fields = self.fields(value, "theme", &["base", "colors", "font", "size"])?;
        let mut theme = GameTheme::default();
        for (name, v) in fields {
            let at = join("theme", name);
            match name.as_str() {
                "base" => {
                    let s = self.text(v, &at)?;
                    theme.base = ThemeKind::from_name(s).ok_or_else(|| {
                        self.fail(&at, "the base is `dark`, `light` or `high-contrast`")
                    })?;
                }
                "colors" => {
                    let Value::Struct(roles) = v else {
                        return Err(self.fail(&at, "a `{ role: \"#rrggbb\" }` struct is expected"));
                    };
                    for (role, c) in roles {
                        let at = join(&at, role);
                        let role = ColorRole::from_name(role)
                            .ok_or_else(|| self.fail(&at, "not a colour role of the theme"))?;
                        theme.colors.push((role, self.color(c, &at)?));
                    }
                }
                "size" => theme.size = Some(self.text_size(v, &at)?),
                _ => theme.font = Some(self.text(v, &at)?.to_owned()),
            }
        }
        Ok(theme)
    }

    /// The elements of `value`; `row` inside a list template.
    fn list(&self, value: &Value, at: &str, depth: usize, row: bool) -> Result<Vec<Element>> {
        let Value::List(items) = value else {
            return Err(self.fail(at, "a `[ ... ]` list of elements is expected"));
        };
        if depth >= MAX_DEPTH {
            return Err(self.fail(at, "elements nest at most 16 deep"));
        }
        let mut out: Vec<Element> = Vec::with_capacity(items.len());
        for (i, item) in items.iter().enumerate() {
            let at = format!("{at}[{i}]");
            let element = self.element(item, &at, depth, row)?;
            if out.iter().any(|e| e.key == element.key) {
                return Err(self.fail(
                    &join(&at, "key"),
                    format!("the key `{}` is used by a sibling", element.key),
                ));
            }
            out.push(element);
        }
        Ok(out)
    }

    /// One element; `row` inside a list template.
    pub(crate) fn element(
        &self,
        value: &Value,
        at: &str,
        depth: usize,
        row: bool,
    ) -> Result<Element> {
        let fields = self.fields(value, at, &ELEMENT_FIELDS)?;
        let get = |name: &str| fields.iter().find(|(n, _)| n == name).map(|(_, v)| v);
        let kind_at = join(at, "kind");
        let kind_name = self.text(
            get("kind").ok_or_else(|| self.fail(&kind_at, "the field is missing"))?,
            &kind_at,
        )?;
        let kind = ElementKind::from_name(kind_name).ok_or_else(|| {
            self.fail(
                &kind_at,
                format!(
                    "unknown kind `{kind_name}`; the kinds are panel, label, image, button, bar, list and scroll"
                ),
            )
        })?;
        if row && kind == ElementKind::List {
            return Err(self.fail(at, "a list row cannot hold a list"));
        }
        let key_at = join(at, "key");
        let key = self.name(
            get("key").ok_or_else(|| self.fail(&key_at, "the field is missing"))?,
            &key_at,
        )?;
        let mut element = Element {
            key,
            kind,
            text: String::new(),
            format: None,
            bind: None,
            press: None,
            image: None,
            layout: ElementLayout::default(),
            color: None,
            size: None,
            focusable: None,
            nav: ElementNav::default(),
            children: Vec::new(),
            template: None,
            row_key: None,
            row_height: None,
        };
        for (name, v) in fields {
            let at = join(at, name);
            self.allowed(kind, name, &at)?;
            let l = &mut element.layout;
            match name.as_str() {
                "text" => self.text(v, &at)?.clone_into(&mut element.text),
                "format" => element.format = Some(self.text(v, &at)?.to_owned()),
                "bind" => element.bind = Some(self.bind(v, &at, kind, row)?),
                "template" | "row_key" | "row_height" => {
                    self.list_field(&mut element, name, v, &at, depth)?;
                }
                "action" | "event" => self.press(&mut element, name, v, &at, row)?,
                "image" => element.image = Some(self.text(v, &at)?.to_owned()),
                "anchor" => l.anchor = Some(self.anchor(v, &at)?),
                "width" => l.width = Some(self.length(v, &at)?),
                "height" => l.height = Some(self.length(v, &at)?),
                "direction" => {
                    l.row = match self.text(v, &at)? {
                        "row" => true,
                        "column" => false,
                        _ => return Err(self.fail(&at, "the direction is `row` or `column`")),
                    };
                }
                "gap" => l.gap = self.length(v, &at)?,
                "padding" => l.padding = self.length(v, &at)?,
                "grow" => l.grow = self.length(v, &at)?,
                "color" => element.color = Some(self.color(v, &at)?),
                "size" => element.size = Some(self.text_size(v, &at)?),
                "focusable" => element.focusable = Some(self.flag(v, &at)?),
                "nav_up" => element.nav.up = Some(self.key_path(v, &at)?),
                "nav_down" => element.nav.down = Some(self.key_path(v, &at)?),
                "nav_left" => element.nav.left = Some(self.key_path(v, &at)?),
                "nav_right" => element.nav.right = Some(self.key_path(v, &at)?),
                "children" => element.children = self.list(v, &at, depth + 1, row)?,
                _ => {}
            }
        }
        if kind == ElementKind::Image && element.image.is_none() {
            return Err(self.fail(&join(at, "image"), "an image names its picture"));
        }
        if kind == ElementKind::List {
            self.check_list(&element, at)?;
        }
        Ok(element)
    }

    /// The `action` or the `event` of a button; in a list row only an event (it carries the
    /// row).
    fn press(&self, e: &mut Element, name: &str, v: &Value, at: &str, row: bool) -> Result<()> {
        if row && name == "action" {
            let reason = "a button in a list row raises an `event`, which carries its row";
            return Err(self.fail(at, reason));
        }
        if e.press.is_some() {
            return Err(self.fail(at, "a button has an `action` or an `event`, not both"));
        }
        let n = self.name(v, at)?;
        e.press = Some(if name == "action" {
            Press::Action(n)
        } else {
            Press::Event(n)
        });
        Ok(())
    }

    /// Refuses a field the kind does not take.
    fn allowed(&self, kind: ElementKind, field: &str, at: &str) -> Result<()> {
        use ElementKind as K;
        let ok = match field {
            "text" | "size" => matches!(kind, K::Label | K::Button),
            "format" => kind == K::Label,
            "bind" => matches!(kind, K::Label | K::Bar | K::List),
            "action" | "event" => kind == K::Button,
            "image" => kind == K::Image,
            "direction" | "gap" | "padding" | "children" => matches!(kind, K::Panel | K::Scroll),
            "template" | "row_key" | "row_height" => kind == K::List,
            _ => true,
        };
        if ok {
            Ok(())
        } else {
            Err(self.fail(at, format!("a {} does not take this field", kind.name())))
        }
    }

    fn anchor(&self, value: &Value, at: &str) -> Result<AnchorSpec> {
        let fields = self.fields(value, at, &["left", "right", "top", "bottom"])?;
        let mut a = AnchorSpec::default();
        for (name, v) in fields {
            let len = Some(self.length(v, &join(at, name))?);
            match name.as_str() {
                "left" => a.left = len,
                "right" => a.right = len,
                "top" => a.top = len,
                _ => a.bottom = len,
            }
        }
        Ok(a)
    }
}

pub(crate) fn join(at: &str, name: &str) -> String {
    if at.is_empty() {
        name.to_owned()
    } else {
        format!("{at}.{name}")
    }
}
