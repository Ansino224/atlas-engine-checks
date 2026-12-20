//! Many element edits of one document in one pass, and the move of an element as text.
//!
//! [`Editor::edit_elements`] gives, byte for byte, what [`Editor::insert_element`] and
//! [`Editor::remove_element`] give when called one after another: every edit addresses the
//! document as the edits before it left it, and the same splices are computed. What it saves is
//! the reading: the text is parsed once before and once after, and between the edits only the
//! places of the values are kept up to date (each relative to the value that holds it, so an
//! edit moves the later items of one list and not the whole document).

use atlas_core::Result;
use atlas_reflect::Value;

use super::{
    attached_start, insert, items_of, line_start, model_mut, remove_item, rest_of_line, skip_blank,
    skip_space, starts_line, Body, Editor, Item, Kind, Node, Piece, Scan, Step,
};

/// One edit of a list of a document.
#[derive(Clone, Debug, PartialEq)]
pub enum ElementEdit {
    /// Makes `value` the element `list[index]` (the length appends), as [`Editor::insert_element`].
    Insert {
        /// The path of the list.
        list: Vec<Step>,
        /// The place of the new element.
        index: usize,
        /// The element.
        value: Value,
    },
    /// Removes `list[index]` with its comments, as [`Editor::remove_element`].
    Remove {
        /// The path of the list.
        list: Vec<Step>,
        /// The element to remove.
        index: usize,
    },
}

impl ElementEdit {
    fn list(&self) -> &[Step] {
        match self {
            Self::Insert { list, .. } | Self::Remove { list, .. } => list,
        }
    }

    fn element(&self) -> Vec<Step> {
        let (Self::Insert { list, index, .. } | Self::Remove { list, index }) = self;
        let mut path = list.clone();
        path.push(Step::Index(*index));
        path
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shape {
    Scalar,
    List,
    Struct,
}

/// A value in the text: where it starts, counted from the start of the value that holds it.
struct Rel {
    name: String,
    at: usize,
    len: usize,
    shape: Shape,
    kids: Vec<Rel>,
}

fn rel(name: String, node: Node, base: usize) -> Rel {
    let start = node.start;
    let (shape, kids) = match node.kind {
        Kind::Scalar => (Shape::Scalar, Vec::new()),
        Kind::List(elements) => (
            Shape::List,
            elements
                .into_iter()
                .map(|n| rel(String::new(), n, start))
                .collect(),
        ),
        Kind::Struct(fields) => (
            Shape::Struct,
            fields
                .into_iter()
                .map(|f| rel(f.name, f.node, start))
                .collect(),
        ),
    };
    Rel {
        name,
        at: start - base,
        len: node.end - start,
        shape,
        kids,
    }
}

/// Bytes an edit added and removed.
#[derive(Clone, Copy, Default)]
struct Change {
    added: usize,
    removed: usize,
}

impl Change {
    fn shift(self, place: usize) -> usize {
        place + self.added - self.removed
    }
}

impl Editor<'_> {
    /// Applies the edits in order, each to the document as the ones before it left it. The
    /// result is the text that the single edits give one after another, byte for byte; when an
    /// edit is not valid nothing is returned but its error, the one the single edit gives.
    ///
    /// # Errors
    /// The parser's error if `text` does not read; `ATL-FORMAT-0012` naming the path of the
    /// first edit that cannot be applied, or of the last edit if the result would not read.
    pub fn edit_elements(&self, text: &str, edits: &[ElementEdit]) -> Result<String> {
        let (document, root) = self.read(text)?;
        let mut tree = rel(String::new(), root, 0);
        let mut out = text.to_owned();
        let mut expected = document.value;
        for edit in edits {
            self.descend(&mut out, &mut tree, 0, 0, edit)?;
            let Some(Value::List(items)) = model_mut(&mut expected, edit.list()) else {
                return Err(self.bad(edit.list(), "the value is not a list"));
            };
            match edit {
                ElementEdit::Insert { index, value, .. } => items.insert(*index, value.clone()),
                ElementEdit::Remove { index, .. } => {
                    items.remove(*index);
                }
            }
        }
        let last = edits.last().map(ElementEdit::element).unwrap_or_default();
        self.finish(&out, Vec::new(), &document.header, expected, &last)
    }

    /// Walks to the list of the edit, applies it there and moves what follows it on the way back.
    fn descend(
        &self,
        text: &mut String,
        node: &mut Rel,
        base: usize,
        depth: usize,
        edit: &ElementEdit,
    ) -> Result<Change> {
        let start = base + node.at;
        let list = edit.list();
        let Some(step) = list.get(depth) else {
            return self.apply(text, node, start, edit);
        };
        let here = &list[..=depth];
        let k = match (step, node.shape) {
            (Step::Field(name), Shape::Struct) => node
                .kids
                .iter()
                .position(|kid| &kid.name == name)
                .ok_or_else(|| self.bad(here, "the struct has no such field"))?,
            (Step::Index(index), Shape::List) => {
                let count = node.kids.len();
                if *index >= count {
                    let reason = format!("the list has {count} elements, no index {index}");
                    return Err(self.bad(here, &reason));
                }
                *index
            }
            (Step::Field(_), _) => return Err(self.bad(here, "the value is not a struct")),
            (Step::Index(_), _) => return Err(self.bad(here, "the value is not a list")),
        };
        let change = self.descend(text, &mut node.kids[k], start, depth + 1, edit)?;
        for later in &mut node.kids[k + 1..] {
            later.at = change.shift(later.at);
        }
        node.len = change.shift(node.len);
        Ok(change)
    }

    /// Applies the edit to the list `node`, which starts at `start` of the text.
    fn apply(
        &self,
        text: &mut String,
        node: &mut Rel,
        start: usize,
        edit: &ElementEdit,
    ) -> Result<Change> {
        let items: Vec<Item> = node
            .kids
            .iter()
            .map(|kid| Item {
                start: start + kid.at,
                end: start + kid.at + kid.len,
            })
            .collect();
        let count = items.len();
        let mut splices = match edit {
            ElementEdit::Insert { list, index, value } => {
                if node.shape != Shape::List {
                    return Err(self.bad(list, "the value is not a list"));
                }
                if *index > count {
                    let reason = format!("index {index} is past the end of {count} elements");
                    return Err(self.bad(list, &reason));
                }
                let container = Node {
                    start,
                    end: start + node.len,
                    kind: Kind::Scalar,
                };
                insert(text, &container, &items, *index, &Piece::of(None, value))?
            }
            ElementEdit::Remove { index, .. } => {
                if node.shape != Shape::List {
                    return Err(self.bad(&edit.element(), "the value is not a list"));
                }
                if *index >= count {
                    let reason = format!("the list has {count} elements, no index {index}");
                    return Err(self.bad(&edit.element(), &reason));
                }
                remove_item(text, &items, *index)
            }
        };
        // From the last to the first, so the places of the splices still to apply stay true.
        splices.sort_by_key(|s| std::cmp::Reverse(s.at));
        let mut change = Change::default();
        for s in &splices {
            text.replace_range(s.at..s.at + s.remove, &s.text);
            let one = Change {
                added: s.text.len(),
                removed: s.remove,
            };
            for kid in &mut node.kids {
                if start + kid.at >= s.at + s.remove {
                    kid.at = one.shift(kid.at);
                }
            }
            change.added += one.added;
            change.removed += one.removed;
        }
        node.len = change.shift(node.len);
        match edit {
            ElementEdit::Remove { index, .. } => {
                node.kids.remove(*index);
            }
            ElementEdit::Insert { list, index, .. } => {
                // The new element is what follows the one before it (and its comma).
                let from = match index.checked_sub(1).and_then(|p| node.kids.get(p)) {
                    Some(previous) => {
                        let after = skip_space(text, start + previous.at + previous.len);
                        after + usize::from(text[after..].starts_with(','))
                    }
                    None => start + 1,
                };
                let found = Scan { text, at: from }.node();
                let new = found.ok_or_else(|| self.bad(list, "the value could not be located"))?;
                node.kids.insert(*index, rel(String::new(), new, start));
            }
        }
        Ok(change)
    }

    /// Moves the element `list[from]` so that it becomes `list[to]`, as text: comments inside
    /// it are kept, and so are the comment lines directly above it and the comment after it on
    /// its line when its new place has lines of its own. The same place returns the text as it is.
    ///
    /// # Errors
    /// As [`Editor::set`]; also if `list` is not a list or has no element `from` or `to`.
    pub fn move_element(
        &self,
        text: &str,
        list: &[Step],
        from: usize,
        to: usize,
    ) -> Result<String> {
        let (document, root) = self.read(text)?;
        let node = self.walk(&root, list)?;
        let Kind::List(_) = &node.kind else {
            return Err(self.bad(list, "the value is not a list"));
        };
        let items = items_of(node);
        let count = items.len();
        let mut path = list.to_vec();
        for index in [from, to] {
            if index >= count {
                path.push(Step::Index(index));
                let reason = format!("the list has {count} elements, no index {index}");
                return Err(self.bad(&path, &reason));
            }
        }
        if from == to {
            return Ok(text.to_owned());
        }
        path.push(Step::Index(to));
        let item = &items[from];
        let after = skip_blank(text, item.end);
        let past = after + usize::from(text[after..].starts_with(','));
        let past = if past == after { item.end } else { past };
        let own_lines = starts_line(text, item.start)
            .then(|| rest_of_line(text, past))
            .flatten();
        let (above, trailing) = own_lines.map_or(("", ""), |next| {
            let line = line_start(text, item.start);
            (
                &text[attached_start(text, line)..line],
                text[past..next].trim_end_matches(['\r', '\n']),
            )
        });
        let piece = Piece {
            above,
            trailing,
            name: None,
            body: Body::Text(&text[item.start..item.end]),
        };
        let mut cut = remove_item(text, &items, from);
        cut.sort_by_key(|s| std::cmp::Reverse(s.at));
        let mut without = text.to_owned();
        for s in &cut {
            without.replace_range(s.at..s.at + s.remove, &s.text);
        }
        let mut scan = Scan {
            text: &without,
            at: without.find('\n').unwrap_or(without.len()),
        };
        let unlocated = || self.bad(&path, "the value could not be located");
        let root = scan.node().ok_or_else(unlocated)?;
        let node = self.walk(&root, list)?;
        let splices = insert(&without, node, &items_of(node), to, &piece)?;
        let mut expected = document.value;
        let Some(Value::List(elements)) = model_mut(&mut expected, list) else {
            return Err(unlocated());
        };
        let element = elements.remove(from);
        elements.insert(to, element);
        self.finish(&without, splices, &document.header, expected, &path)
    }
}
