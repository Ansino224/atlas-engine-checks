//! The text form of a dock tree: a small deterministic document with a version integer.
//!
//! ```text
//! atlas-dock 2
//! docked px
//!   split row 270 656
//!     stack 0 a b
//!     stack 0 c
//! closed b
//! float 10 20 300 200
//!   stack 0 d
//! ```
//!
//! A node is one line indented by two spaces per level; a split lists one weight per child and
//! is followed by its children; a stack lists the active tab index and the panel ids. `px` says
//! the weights are logical pixels ([`DockTree::to_pixels`]); `closed` lists the panels of the
//! tree that are not shown. Numbers print in the shortest form that reads back to the same bits.
//! Version 1 (2026-11) had neither `px` nor `closed`, and reads as it was. A document of a newer
//! version (`ATL-UI-0011`) or with anything out of form (`ATL-UI-0012`) is refused whole.

use std::fmt::Write as _;

use atlas_core::{err, AtlasError, Result};

use crate::containers::dock::{DockNode, DockTree, FloatingWindow, TabStack, MAX_DEPTH};
use crate::errors::{LAYOUT_DOCUMENT_DAMAGED, LAYOUT_DOCUMENT_NEWER};
use crate::layout::Axis;

/// The version this engine writes and the newest it reads.
const VERSION: u32 = 2; // fixed: 2 added pixel sizes and closed panels (CU-1)

fn damaged(line: usize, reason: &str) -> AtlasError {
    err!(LAYOUT_DOCUMENT_DAMAGED, line = line, reason = reason)
}

fn write_node(out: &mut String, node: &DockNode, indent: usize) {
    let pad = " ".repeat(indent);
    match node {
        DockNode::Stack(s) => {
            let _ = write!(out, "{pad}stack {}", s.active);
            for tab in &s.tabs {
                let _ = write!(out, " {tab}");
            }
            out.push('\n');
        }
        DockNode::Split {
            axis,
            weights,
            children,
        } => {
            let name = if *axis == Axis::Row { "row" } else { "column" };
            let _ = write!(out, "{pad}split {name}");
            for w in weights {
                let _ = write!(out, " {w}");
            }
            out.push('\n');
            for child in children {
                write_node(out, child, indent + 2);
            }
        }
    }
}

/// The lines of a document with their number and indentation.
struct Lines<'a> {
    lines: Vec<(usize, usize, Vec<&'a str>)>,
    at: usize,
}

impl<'a> Lines<'a> {
    fn new(text: &'a str) -> Self {
        let lines = text
            .lines()
            .enumerate()
            .filter(|(_, l)| !l.trim().is_empty())
            .map(|(n, l)| {
                (
                    n + 1,
                    l.len() - l.trim_start_matches(' ').len(),
                    l.split_whitespace().collect(),
                )
            })
            .collect();
        Self { lines, at: 0 }
    }

    fn peek(&self) -> Option<&(usize, usize, Vec<&'a str>)> {
        self.lines.get(self.at)
    }

    fn take(&mut self, indent: usize) -> Result<(usize, Vec<&'a str>)> {
        let (n, found, tokens) = self
            .peek()
            .cloned()
            .ok_or_else(|| damaged(self.lines.last().map_or(1, |l| l.0), "a line is missing"))?;
        if found != indent {
            return Err(damaged(n, "the indentation is not the one of the level"));
        }
        self.at += 1;
        Ok((n, tokens))
    }
}

fn parse_stack(line: usize, tokens: &[&str]) -> Result<TabStack> {
    let active = tokens.get(1).and_then(|t| t.parse::<usize>().ok());
    match (tokens.first(), active) {
        (Some(&"stack"), Some(active)) if tokens.len() > 2 && active < tokens.len() - 2 => {
            Ok(TabStack {
                tabs: tokens[2..].iter().map(ToString::to_string).collect(),
                active,
            })
        }
        _ => Err(damaged(
            line,
            "a stack needs an active tab that exists and its panels",
        )),
    }
}

fn parse_node(lines: &mut Lines<'_>, indent: usize, depth: usize) -> Result<DockNode> {
    let (line, tokens) = lines.take(indent)?;
    if depth > MAX_DEPTH {
        return Err(damaged(line, "the splits are nested too deep"));
    }
    match tokens.first() {
        Some(&"stack") => Ok(DockNode::Stack(parse_stack(line, &tokens)?)),
        Some(&"split") => {
            let axis = match tokens.get(1) {
                Some(&"row") => Axis::Row,
                Some(&"column") => Axis::Column,
                _ => return Err(damaged(line, "a split runs along row or column")),
            };
            let weights: Option<Vec<f32>> =
                tokens[2..].iter().map(|t| t.parse::<f32>().ok()).collect();
            let weights = weights
                .filter(|w| w.len() >= 2 && w.iter().all(|v| v.is_finite() && *v >= 0.0))
                .ok_or_else(|| {
                    damaged(line, "a split lists two or more weights of zero or more")
                })?;
            let children = weights
                .iter()
                .map(|_| parse_node(lines, indent + 2, depth + 1))
                .collect::<Result<Vec<_>>>()?;
            Ok(DockNode::Split {
                axis,
                weights,
                children,
            })
        }
        _ => Err(damaged(line, "a line is neither a split nor a stack")),
    }
}

impl DockTree {
    /// The text form of the layout.
    #[must_use]
    pub fn to_text(&self) -> String {
        let mut out = format!("atlas-dock {VERSION}\n");
        if let Some(root) = &self.root {
            out.push_str(if self.pixels {
                "docked px\n"
            } else {
                "docked\n"
            });
            write_node(&mut out, root, 2);
        }
        if !self.closed.is_empty() {
            out.push_str("closed");
            for id in &self.closed {
                let _ = write!(out, " {id}");
            }
            out.push('\n');
        }
        for window in &self.floating {
            let [x, y, w, h] = window.rect;
            let _ = writeln!(out, "float {x} {y} {w} {h}");
            write_node(&mut out, &DockNode::Stack(window.stack.clone()), 2);
        }
        out
    }

    /// Reads the text form.
    ///
    /// # Errors
    /// `ATL-UI-0011` for a newer version, `ATL-UI-0012` for anything else out of form (a
    /// missing or extra line, a split with one child, a stack with no tabs or a missing active
    /// tab, a weight that is negative or not a number, a panel twice, nesting beyond
    /// `MAX_DEPTH`).
    pub fn from_text(text: &str) -> Result<Self> {
        let mut lines = Lines::new(text);
        let (first, header) = lines.take(0)?;
        let version = match header.as_slice() {
            ["atlas-dock", v] => v.parse::<u32>().ok().filter(|v| *v >= 1),
            _ => None,
        }
        .ok_or_else(|| damaged(first, "the first line is not `atlas-dock` and a version"))?;
        if version > VERSION {
            return Err(err!(
                LAYOUT_DOCUMENT_NEWER,
                found = version,
                supported = VERSION
            ));
        }
        let mut tree = Self::default();
        while let Some(&(line, _, _)) = lines.peek() {
            let (_, tokens) = lines.take(0)?;
            match tokens.as_slice() {
                ["docked"] if tree.root.is_none() => {
                    tree.root = Some(parse_node(&mut lines, 2, 0)?);
                }
                ["docked", "px"] if tree.root.is_none() && version >= 2 => {
                    tree.pixels = true;
                    tree.root = Some(parse_node(&mut lines, 2, 0)?);
                }
                ["closed", ids @ ..] if version >= 2 && tree.closed.is_empty() => {
                    tree.closed = ids.iter().map(ToString::to_string).collect();
                }
                ["float", left, top, width, height] => {
                    let rect: Option<Vec<f32>> = [left, top, width, height]
                        .iter()
                        .map(|t| t.parse::<f32>().ok())
                        .collect();
                    let rect = rect
                        .filter(|r| r.iter().all(|v| v.is_finite()))
                        .ok_or_else(|| damaged(line, "a window needs four numbers"))?;
                    let (sline, stoks) = lines.take(2)?;
                    tree.floating.push(FloatingWindow {
                        rect: [rect[0], rect[1], rect[2], rect[3]],
                        stack: parse_stack(sline, &stoks)?,
                    });
                }
                _ => {
                    return Err(damaged(
                        line,
                        "a section is `docked` once, `closed` once or `float` and four numbers",
                    ))
                }
            }
        }
        let last = lines.lines.last().map_or(1, |l| l.0);
        tree.validate().map_err(|e| damaged(last, &e.to_string()))?;
        Ok(tree)
    }
}
