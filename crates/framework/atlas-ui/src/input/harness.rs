//! The interaction-script harness: a tiny text format that drives the router and records the
//! resulting actions as lines, so a test reads like a scenario.
//!
//! ```text
//! move 10 20; down left; move 30 20; up left; key shift+Tab; wait 600; wheel 0 30
//! ```
//!
//! Statements are separated by `;` or line ends. The pointer position is the last `move`; the
//! input clock moves only by `wait` and `time`.

use std::fmt;

use crate::commands::{route_key, Context, Shortcuts};
use crate::input::event::{
    Action, Button, InputEvent, Key, KeyEvent, Modifiers, PointerEvent, PointerKind,
};
use crate::input::router::InputRouter;
use crate::input::script::Names;
use crate::key::WidgetKey;
use crate::layout::NoMeasure;
use crate::widgets::{FieldInput, Output, WidgetEvent, Widgets};
use crate::UiTree;
use atlas_ui_style::component::StateFlags;

/// A script statement.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Move the pointer.
    Move([f32; 2]),
    /// Press a button at the last position.
    Down(Button),
    /// Release a button at the last position.
    Up(Button),
    /// Turn the wheel.
    Wheel([f32; 2]),
    /// The platform cancels the pointer.
    Cancel,
    /// A key press (or release) with modifiers.
    Key {
        /// The key.
        key: Key,
        /// The modifiers.
        modifiers: Modifiers,
        /// Press or release.
        pressed: bool,
    },
    /// Committed text.
    Text(String),
    /// Advance the input clock.
    Wait(u64),
    /// Set the input clock.
    Time(u64),
    /// Focus a named node.
    Focus(String),
    /// Open a focus scope on a named node.
    PushScope(String),
    /// Close the innermost focus scope.
    PopScope,
    /// Check the state of the surface; a failed check is an error.
    Expect(Expect),
}

/// A check of the state of the surface, written `expect <what> <name> [number]`.
#[derive(Clone, Debug, PartialEq)]
pub enum Expect {
    /// The named node has keyboard focus.
    Focus(String),
    /// The named widget is checked.
    Checked(String),
    /// The named node is selected (a tab).
    Selected(String),
    /// The named node is disabled.
    Disabled(String),
    /// The named popup is open.
    Open(String),
    /// The named popup is closed.
    Closed(String),
    /// The named slider has this value.
    Value(String, f64),
    /// The log holds `command <id>`.
    Command(String),
    /// The tooltip is showing for the named node.
    Tooltip(String),
    /// No tooltip is showing.
    NoTooltip,
    /// The named text field holds this text (the rest of the statement, may be empty).
    Text(String, String),
    /// The named text field has this selected byte range.
    Selection(String, [usize; 2]),
}

/// What a scenario runs after the widget driver on every statement: a system that reads the
/// widget events (the text fields of `atlas-ui-text`) and answers with log lines.
pub trait ScenarioHost: fmt::Debug {
    /// Reacts to the widget events of one statement at input time `now_ms`.
    fn after(
        &mut self,
        tree: &mut UiTree,
        router: &mut InputRouter,
        widgets: &mut Widgets,
        events: &[WidgetEvent],
        now_ms: u64,
    ) -> Vec<String>;
}

/// A script that cannot be read or run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptError {
    /// The statement.
    pub statement: String,
    /// What is wrong with it.
    pub reason: &'static str,
}

impl fmt::Display for ScriptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "`{}`: {}", self.statement, self.reason)
    }
}

impl std::error::Error for ScriptError {}

fn bad(statement: &str, reason: &'static str) -> ScriptError {
    ScriptError {
        statement: statement.to_owned(),
        reason,
    }
}

fn button_name(b: Button) -> String {
    match b {
        Button::Left => "left".to_owned(),
        Button::Middle => "middle".to_owned(),
        Button::Right => "right".to_owned(),
        Button::Other(n) => format!("other{n}"),
    }
}

fn parse_button(word: Option<&str>) -> Option<Button> {
    match word.unwrap_or("left") {
        "left" => Some(Button::Left),
        "middle" => Some(Button::Middle),
        "right" => Some(Button::Right),
        w => w.strip_prefix("other")?.parse().ok().map(Button::Other),
    }
}

const KEY_NAMES: [(&str, Key); 14] = [
    ("Tab", Key::Tab),
    ("Enter", Key::Enter),
    ("Space", Key::Space),
    ("Escape", Key::Escape),
    ("Up", Key::Up),
    ("Down", Key::Down),
    ("Left", Key::Left),
    ("Right", Key::Right),
    ("Home", Key::Home),
    ("End", Key::End),
    ("PageUp", Key::PageUp),
    ("PageDown", Key::PageDown),
    ("Backspace", Key::Backspace),
    ("Delete", Key::Delete),
]; // fixed: the named keys of the script format

fn key_name(key: Key) -> String {
    if let Some((n, _)) = KEY_NAMES.iter().find(|(_, k)| *k == key) {
        return (*n).to_owned();
    }
    match key {
        Key::F(n) => format!("F{n}"),
        Key::Char(c) => c.to_string(),
        _ => String::new(),
    }
}

fn parse_key(word: &str) -> Option<Key> {
    if let Some((_, k)) = KEY_NAMES.iter().find(|(n, _)| *n == word) {
        return Some(*k);
    }
    if let Some(n) = word.strip_prefix('F').and_then(|n| n.parse::<u8>().ok()) {
        return Some(Key::F(n));
    }
    let mut chars = word.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => Some(Key::Char(c)),
        _ => None,
    }
}

const MOD_NAMES: [(&str, Modifiers); 4] = [
    ("shift", Modifiers::SHIFT),
    ("ctrl", Modifiers::CTRL),
    ("alt", Modifiers::ALT),
    ("meta", Modifiers::META),
]; // fixed: the modifier names of the script format

impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Move(p) => write!(f, "move {} {}", p[0], p[1]),
            Self::Down(b) => write!(f, "down {}", button_name(*b)),
            Self::Up(b) => write!(f, "up {}", button_name(*b)),
            Self::Wheel(d) => write!(f, "wheel {} {}", d[0], d[1]),
            Self::Cancel => f.write_str("cancel"),
            Self::Key {
                key,
                modifiers,
                pressed,
            } => {
                f.write_str(if *pressed { "key " } else { "keyup " })?;
                for (n, m) in MOD_NAMES {
                    if modifiers.contains(m) {
                        write!(f, "{n}+")?;
                    }
                }
                f.write_str(&key_name(*key))
            }
            Self::Text(t) => write!(f, "text {t}"),
            Self::Wait(n) => write!(f, "wait {n}"),
            Self::Time(n) => write!(f, "time {n}"),
            Self::Focus(n) => write!(f, "focus {n}"),
            Self::PushScope(n) => write!(f, "push {n}"),
            Self::PopScope => f.write_str("pop"),
            Self::Expect(e) => match e {
                Expect::Focus(n) => write!(f, "expect focus {n}"),
                Expect::Checked(n) => write!(f, "expect checked {n}"),
                Expect::Selected(n) => write!(f, "expect selected {n}"),
                Expect::Disabled(n) => write!(f, "expect disabled {n}"),
                Expect::Open(n) => write!(f, "expect open {n}"),
                Expect::Closed(n) => write!(f, "expect closed {n}"),
                Expect::Value(n, v) => write!(f, "expect value {n} {v}"),
                Expect::Command(n) => write!(f, "expect command {n}"),
                Expect::Tooltip(n) => write!(f, "expect tooltip {n}"),
                Expect::NoTooltip => f.write_str("expect no_tooltip"),
                Expect::Text(n, t) => write!(f, "expect text {n} {t}"),
                Expect::Selection(n, r) => write!(f, "expect selection {n} {} {}", r[0], r[1]),
            },
        }
    }
}

fn two(args: &str, statement: &str) -> Result<[f32; 2], ScriptError> {
    let mut it = args.split_whitespace().map(str::parse::<f32>);
    match (it.next(), it.next(), it.next()) {
        (Some(Ok(a)), Some(Ok(b)), None) if a.is_finite() && b.is_finite() => Ok([a, b]),
        _ => Err(bad(statement, "expected two numbers")),
    }
}

fn parse_modifiers<'a>(
    args: &'a str,
    statement: &str,
) -> Result<(Modifiers, &'a str), ScriptError> {
    let mut modifiers = Modifiers::NONE;
    let mut rest = args;
    while let Some((m, tail)) = rest.split_once('+') {
        if tail.is_empty() {
            break;
        }
        let (_, bit) = MOD_NAMES
            .iter()
            .find(|(n, _)| *n == m)
            .ok_or_else(|| bad(statement, "unknown modifier"))?;
        modifiers = modifiers.with(*bit);
        rest = tail;
    }
    Ok((modifiers, rest))
}

fn parse_expect(args: &str, statement: &str) -> Result<Expect, ScriptError> {
    let (what, rest) = args
        .split_once(char::is_whitespace)
        .map_or((args, ""), |(w, r)| (w, r.trim()));
    let name = || {
        if rest.is_empty() {
            Err(bad(statement, "expected a name"))
        } else {
            Ok(rest.to_owned())
        }
    };
    Ok(match what {
        "focus" => Expect::Focus(name()?),
        "checked" => Expect::Checked(name()?),
        "selected" => Expect::Selected(name()?),
        "disabled" => Expect::Disabled(name()?),
        "open" => Expect::Open(name()?),
        "closed" => Expect::Closed(name()?),
        "command" => Expect::Command(name()?),
        "tooltip" => Expect::Tooltip(name()?),
        "no_tooltip" => Expect::NoTooltip,
        "text" => {
            let (n, t) = rest.split_once(' ').unwrap_or((rest, ""));
            if n.is_empty() {
                return Err(bad(statement, "expected a name"));
            }
            Expect::Text(n.to_owned(), t.to_owned())
        }
        "selection" => {
            let mut it = rest.split_whitespace();
            let n = it.next().ok_or_else(|| bad(statement, "expected a name"))?;
            let mut num = || {
                it.next()
                    .and_then(|v| v.parse::<usize>().ok())
                    .ok_or_else(|| bad(statement, "expected two whole numbers"))
            };
            let r = [num()?, num()?];
            Expect::Selection(n.to_owned(), r)
        }
        "value" => {
            let (n, v) = rest
                .split_once(char::is_whitespace)
                .ok_or_else(|| bad(statement, "expected a name and a number"))?;
            let v = v
                .trim()
                .parse::<f64>()
                .map_err(|_| bad(statement, "expected a number"))?;
            Expect::Value(n.to_owned(), v)
        }
        _ => return Err(bad(statement, "unknown expectation")),
    })
}

fn parse_step(statement: &str) -> Result<Step, ScriptError> {
    let (verb, args) = statement
        .split_once(char::is_whitespace)
        .map_or((statement, ""), |(v, a)| (v, a.trim()));
    let number = || {
        args.parse::<u64>()
            .map_err(|_| bad(statement, "expected a whole number"))
    };
    let name = || {
        if args.is_empty() {
            Err(bad(statement, "expected a name"))
        } else {
            Ok(args.to_owned())
        }
    };
    Ok(match verb {
        "move" => Step::Move(two(args, statement)?),
        "wheel" => Step::Wheel(two(args, statement)?),
        "down" | "up" => {
            let b = parse_button(args.split_whitespace().next())
                .ok_or_else(|| bad(statement, "unknown button"))?;
            if verb == "down" {
                Step::Down(b)
            } else {
                Step::Up(b)
            }
        }
        "cancel" => Step::Cancel,
        "key" | "keyup" => {
            let (modifiers, rest) = parse_modifiers(args, statement)?;
            let key = parse_key(rest).ok_or_else(|| bad(statement, "unknown key"))?;
            Step::Key {
                key,
                modifiers,
                pressed: verb == "key",
            }
        }
        "text" => Step::Text(args.to_owned()),
        "wait" => Step::Wait(number()?),
        "time" => Step::Time(number()?),
        "focus" => Step::Focus(name()?),
        "push" => Step::PushScope(name()?),
        "pop" => Step::PopScope,
        "expect" => Step::Expect(parse_expect(args, statement)?),
        _ => return Err(bad(statement, "unknown statement")),
    })
}

/// Reads a script: statements separated by `;` or line ends.
///
/// # Errors
/// A statement that is not part of the format.
pub fn parse(text: &str) -> Result<Vec<Step>, ScriptError> {
    text.split([';', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(parse_step)
        .collect()
}

/// The canonical text of a script, one `;` between statements.
#[must_use]
pub fn to_text(steps: &[Step]) -> String {
    let parts: Vec<String> = steps.iter().map(ToString::to_string).collect();
    parts.join("; ")
}

/// Drives a router with a script and records the log.
#[derive(Debug)]
pub struct Runner {
    /// The router under test.
    pub router: InputRouter,
    /// The names of the script.
    pub names: Names,
    /// One line per action so far.
    pub log: Vec<String>,
    /// The widget driver; empty unless the scenario binds widgets.
    pub widgets: Widgets,
    /// The shortcuts offered to key events before the router; none by default.
    pub shortcuts: Option<Shortcuts>,
    /// The `when` context of the shortcuts.
    pub context: Context,
    /// What runs after the widget driver (a text field system); none by default.
    pub host: Option<Box<dyn ScenarioHost>>,
    time: u64,
    pos: [f32; 2],
}

impl Runner {
    /// A runner at time zero with the pointer at the origin.
    #[must_use]
    pub fn new(router: InputRouter, names: Names) -> Self {
        Self {
            router,
            names,
            log: Vec::new(),
            widgets: Widgets::new(),
            shortcuts: None,
            context: Context::new(),
            host: None,
            time: 0,
            pos: [0.0; 2],
        }
    }

    /// The input clock.
    #[must_use]
    pub fn time(&self) -> u64 {
        self.time
    }

    /// Runs a script; the log grows by what it did.
    ///
    /// # Errors
    /// A statement that is not part of the format, or a name that is not known.
    pub fn run(&mut self, tree: &mut UiTree, text: &str) -> Result<(), ScriptError> {
        for step in parse(text)? {
            self.step(tree, &step)?;
        }
        Ok(())
    }

    fn key(&self, name: &str, step: &Step) -> Result<WidgetKey, ScriptError> {
        self.names
            .key(name)
            .ok_or_else(|| bad(&step.to_string(), "unknown name"))
    }

    fn step(&mut self, tree: &mut UiTree, step: &Step) -> Result<(), ScriptError> {
        let mut out = Vec::new();
        let pointer = |kind, pos, time| PointerEvent::new(kind, pos, time);
        let event = match step {
            Step::Move(p) => {
                self.pos = *p;
                Some(InputEvent::Pointer(pointer(
                    PointerKind::Move,
                    *p,
                    self.time,
                )))
            }
            Step::Down(b) => Some(InputEvent::Pointer(
                pointer(PointerKind::Down, self.pos, self.time).button(*b),
            )),
            Step::Up(b) => Some(InputEvent::Pointer(
                pointer(PointerKind::Up, self.pos, self.time).button(*b),
            )),
            Step::Wheel(d) => Some(InputEvent::Pointer(
                pointer(PointerKind::Wheel, self.pos, self.time).wheel(*d),
            )),
            Step::Cancel => Some(InputEvent::Pointer(pointer(
                PointerKind::Cancel,
                self.pos,
                self.time,
            ))),
            Step::Key {
                key,
                modifiers,
                pressed,
            } => {
                let mut e = KeyEvent::press(*key).modifiers(*modifiers);
                e.pressed = *pressed;
                Some(InputEvent::Key(e))
            }
            Step::Text(t) => Some(InputEvent::Text(t.clone())),
            Step::Wait(n) => {
                self.time = self.time.saturating_add(*n);
                None
            }
            Step::Time(n) => {
                self.time = *n;
                None
            }
            Step::Focus(n) => {
                let key = self.key(n, step)?;
                self.router
                    .focus(tree, key, &mut out)
                    .map_err(|_| bad(&step.to_string(), "the node does not exist"))?;
                None
            }
            Step::PushScope(n) => {
                let key = self.key(n, step)?;
                self.router
                    .push_scope(tree, key, None, &mut out)
                    .map_err(|_| bad(&step.to_string(), "the node does not exist"))?;
                None
            }
            Step::PopScope => {
                self.router.pop_scope(tree, &mut out);
                None
            }
            Step::Expect(_) => None,
        };
        if let Some(event) = event {
            match (&event, self.shortcuts.as_mut()) {
                (InputEvent::Key(k), Some(sh)) => {
                    route_key(
                        &mut self.router,
                        tree,
                        sh,
                        &self.context,
                        k,
                        self.time,
                        &mut out,
                    );
                }
                _ => self.router.handle(tree, &event, &mut out),
            }
        }
        let mut wo = Output::default();
        self.widgets
            .handle(tree, &mut self.router, &out, self.time, &mut wo);
        if matches!(step, Step::Wait(_) | Step::Time(_)) {
            self.widgets.tick(tree, self.time, &mut wo);
        }
        out.extend(wo.actions);
        self.record(tree, &out, &wo.events);
        if self.widgets.take_needs_layout() {
            tree.layout_pass(&mut NoMeasure)
                .map_err(|_| bad(&step.to_string(), "layout failed"))?;
        }
        if let Step::Expect(e) = step {
            self.check(tree, e, step)?;
        }
        Ok(())
    }

    /// Logs the actions and widget events of a statement and runs the host after them.
    fn record(&mut self, tree: &mut UiTree, out: &[Action], events: &[WidgetEvent]) {
        for action in out {
            self.log.push(self.names.describe(action));
        }
        for e in events {
            self.log.push(self.describe_widget(e));
        }
        if let Some(host) = self.host.as_mut() {
            let lines = host.after(tree, &mut self.router, &mut self.widgets, events, self.time);
            self.log.extend(lines);
        }
    }

    fn describe_widget(&self, e: &WidgetEvent) -> String {
        let n = |k: WidgetKey| self.names.name(k);
        match e {
            WidgetEvent::Pressed(k) => format!("widget pressed {}", n(*k)),
            WidgetEvent::Toggled { node, checked } => {
                format!(
                    "widget toggled {} {}",
                    n(*node),
                    if *checked { "on" } else { "off" }
                )
            }
            WidgetEvent::Chose { group, index } => format!("widget chose {} {index}", n(*group)),
            WidgetEvent::TabSelected { strip, index } => {
                format!("widget tab {} {index}", n(*strip))
            }
            WidgetEvent::Changed { node, value } => format!("widget value {} {value}", n(*node)),
            WidgetEvent::Opened(k) => format!("widget opened {}", n(*k)),
            WidgetEvent::Closed(k) => format!("widget closed {}", n(*k)),
            WidgetEvent::Scrolled { bar, offset } => {
                format!("widget scrolled {} {} {}", n(*bar), offset[0], offset[1])
            }
            WidgetEvent::Resized { split, weights } => {
                format!("widget resized {} {weights:?}", n(*split))
            }
            WidgetEvent::TooltipShown(k) => format!("widget tooltip {}", n(*k)),
            WidgetEvent::TooltipHidden => "widget tooltip hidden".to_owned(),
            WidgetEvent::Field { node, input } => {
                let what = match input {
                    FieldInput::Focus(on) => format!("focus {}", if *on { "on" } else { "off" }),
                    FieldInput::Key(k) => format!("key {}", key_name(k.key)),
                    FieldInput::Text(t) => format!("text {t}"),
                    FieldInput::Ime(_) => "ime".to_owned(),
                    FieldInput::Press { clicks, .. } => format!("press {clicks}"),
                    FieldInput::Drag { .. } => "drag".to_owned(),
                };
                format!("widget field {} {what}", n(*node))
            }
        }
    }

    fn check(&self, tree: &UiTree, expect: &Expect, step: &Step) -> Result<(), ScriptError> {
        let flag = |name: &str, f: StateFlags| {
            self.names
                .key(name)
                .and_then(|k| tree.find(k))
                .and_then(|n| tree.flags(n))
                .is_some_and(|fl| fl.contains(f))
        };
        let ok = match expect {
            Expect::Focus(n) => {
                self.names.key(n).is_some() && self.router.focused() == self.names.key(n)
            }
            Expect::Checked(n) => self
                .names
                .key(n)
                .and_then(|k| self.widgets.access(k))
                .is_some_and(|a| a.checked == Some(true)),
            Expect::Selected(n) => flag(n, StateFlags::SELECTED),
            Expect::Disabled(n) => flag(n, StateFlags::DISABLED),
            Expect::Open(n) => self.names.key(n).is_some_and(|k| self.widgets.is_open(k)),
            Expect::Closed(n) => self.names.key(n).is_some_and(|k| !self.widgets.is_open(k)),
            Expect::Value(n, v) => self
                .names
                .key(n)
                .and_then(|k| self.widgets.access(k))
                .and_then(|a| a.value)
                .is_some_and(|x| (x - v).abs() < 1e-9),
            Expect::Command(id) => self.log.iter().any(|l| *l == format!("command {id}")),
            Expect::Tooltip(n) => self.widgets.tooltip().map(|(k, _)| k) == self.names.key(n),
            Expect::NoTooltip => self.widgets.tooltip().is_none(),
            Expect::Text(n, t) => self
                .names
                .key(n)
                .and_then(|k| self.widgets.access(k))
                .is_some_and(|a| a.text.as_deref() == Some(t.as_str())),
            Expect::Selection(n, r) => self
                .names
                .key(n)
                .and_then(|k| self.widgets.access(k))
                .is_some_and(|a| a.text_selection == Some(*r)),
        };
        if ok {
            Ok(())
        } else {
            Err(bad(&step.to_string(), "expectation failed"))
        }
    }
}
