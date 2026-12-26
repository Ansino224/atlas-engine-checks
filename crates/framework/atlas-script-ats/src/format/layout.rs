//! One line of code: the spaces between tokens, and groups on one line or one item on each.

use super::Piece;
use crate::lexer::STEP;
use crate::syntax::NodeKind as N;
use crate::token::TokenKind as T;

/// The longest line a group may stay on.
const WIDTH: usize = 100; // fixed: language page, section 8.1

/// Writes the tokens of one line of code at `level`.
pub(super) fn write(pieces: &[Piece], level: usize, out: &mut String) {
    out.push_str(&" ".repeat(level * STEP));
    let mut partners = vec![0; pieces.len()];
    let mut open = Vec::new();
    for (i, piece) in pieces.iter().enumerate() {
        if piece.kind.opens() {
            open.push(i);
        } else if piece.kind.closes() {
            if let Some(start) = open.pop() {
                partners[start] = i;
            }
        }
    }
    let column = width(out.rsplit('\n').next().unwrap_or(""));
    Line {
        pieces,
        partners,
        out,
        column,
    }
    .range(0, pieces.len(), level, 0);
}

/// A comment after code: in its own column, at least two spaces away.
pub(super) fn comment(piece: &Piece, out: &mut String) {
    let column = width(out.rsplit('\n').next().unwrap_or(""));
    out.push_str(&" ".repeat(piece.column.saturating_sub(column).max(2)));
    out.push_str(&piece.text);
}

/// The tokens on one line, without the last comma of a group.
pub(super) fn flat(pieces: &[Piece]) -> String {
    let mut out = String::new();
    let mut last: Option<&Piece> = None;
    for piece in pieces {
        if last.is_some_and(|last| space_between(last, piece)) {
            out.push(' ');
        }
        out.push_str(&piece.text);
        last = Some(piece);
    }
    out
}

fn width(text: &str) -> usize {
    text.chars().count()
}

struct Line<'a> {
    pieces: &'a [Piece],
    /// The place of the closing bracket of each opening one.
    partners: Vec<usize>,
    out: &'a mut String,
    column: usize,
}

/// An item of a group that stands one on each line.
#[derive(Default)]
struct Item {
    /// Comments on the lines before it.
    before: Vec<usize>,
    /// Its tokens, comments among them left out when written.
    from: usize,
    to: usize,
    comma: bool,
    /// More of its tokens may come.
    open: bool,
    /// The comment after it on its line.
    after: Option<usize>,
}

impl Line<'_> {
    fn push(&mut self, text: &str) {
        self.out.push_str(text);
        self.column += width(text);
    }

    fn new_line(&mut self, level: usize) {
        self.out.push('\n');
        self.column = 0;
        self.push(&" ".repeat(level * STEP));
    }

    /// Writes the pieces `from..to`; `after` more characters come on the same line.
    fn range(&mut self, from: usize, to: usize, level: usize, after: usize) {
        let mut at = from;
        let mut last = None;
        while at < to {
            let piece = &self.pieces[at];
            if piece.kind == T::Comment {
                at += 1;
                continue;
            }
            if last.is_some_and(|last| space_between(&self.pieces[last], piece)) {
                self.push(" ");
            }
            let end = self.partners[at];
            if end > at + 1 {
                if self.must_open(at, end) || !self.fits(at, end, to, after) {
                    self.open_group(at, end, level);
                } else {
                    self.push(&flat(&self.pieces[at..=end]));
                }
                at = end;
            } else {
                self.push(&piece.text);
            }
            last = Some(at);
            at += 1;
        }
    }

    /// A comment or a last comma is inside, at any depth.
    fn must_open(&self, start: usize, end: usize) -> bool {
        self.pieces[start..=end].windows(2).any(|pair| {
            pair[0].kind == T::Comment || pair[0].kind == T::Comma && pair[1].kind.closes()
        })
    }

    /// The group and what follows it, up to the next group with something inside, end before the
    /// last column.
    fn fits(&self, start: usize, end: usize, to: usize, after: usize) -> bool {
        let next = (end + 1..to).find(|&i| self.partners[i] > i + 1);
        let stop = next.map_or(to, |i| i + 1);
        let more = if next.is_some() { 0 } else { after };
        self.column + width(&flat(&self.pieces[start..stop])) + more <= WIDTH
    }

    /// A group with one item on each line, one level deeper.
    fn open_group(&mut self, start: usize, end: usize, level: usize) {
        let list = !matches!(self.pieces[start].parent, N::Paren | N::Index);
        self.push(&self.pieces[start].text);
        let (items, rest) = self.items(start + 1, end, list);
        for item in items {
            for comment in item.before {
                self.new_line(level + 1);
                self.push(&self.pieces[comment].text);
            }
            self.new_line(level + 1);
            let comma = list || item.comma;
            self.range(item.from, item.to, level + 1, usize::from(comma));
            if comma {
                self.push(",");
            }
            if let Some(after) = item.after {
                comment(&self.pieces[after], self.out);
            }
        }
        for comment in rest {
            self.new_line(level + 1);
            self.push(&self.pieces[comment].text);
        }
        self.new_line(level);
        self.push(&self.pieces[end].text);
    }

    /// The items between two brackets, and the comments after the last one. A list has one between
    /// two commas; one long expression has a part for each of its weakest operators.
    fn items(&self, from: usize, to: usize, list: bool) -> (Vec<Item>, Vec<usize>) {
        let weakest = if list { None } else { self.weakest(from, to) };
        let mut items: Vec<Item> = Vec::new();
        let mut waiting: Vec<usize> = Vec::new();
        let mut current: Option<Item> = None;
        let mut at = from;
        while at < to {
            let piece = &self.pieces[at];
            let next = self.partners[at].max(at) + 1;
            if piece.kind == T::Comment {
                let ends = self.item_ends(at + 1, to, weakest);
                match current.as_mut().or(items.last_mut()) {
                    // In the middle of an item: on the line before it.
                    Some(item) if item.open && !ends => item.before.push(at),
                    Some(item) if !piece.first && item.after.is_none() => item.after = Some(at),
                    _ => waiting.push(at),
                }
            } else if list && piece.kind == T::Comma {
                if let Some(mut item) = current.take() {
                    item.comma = true;
                    item.open = false;
                    items.push(item);
                }
            } else {
                if current.is_some() && weakest.is_some_and(|kind| splits(piece, kind)) {
                    items.extend(current.take());
                }
                let item = current.get_or_insert_with(|| Item {
                    before: std::mem::take(&mut waiting),
                    from: at,
                    open: true,
                    ..Item::default()
                });
                item.to = next;
            }
            at = next;
        }
        items.extend(current);
        (items, waiting)
    }

    /// Nothing but comments comes before the end of the item.
    fn item_ends(&self, from: usize, to: usize, weakest: Option<N>) -> bool {
        let next = self.pieces[from..to].iter().find(|p| p.kind != T::Comment);
        next.is_none_or(|p| p.kind == T::Comma || weakest.is_some_and(|kind| splits(p, kind)))
    }

    /// The operator that groups last in an expression, where a long one is broken.
    fn weakest(&self, from: usize, to: usize) -> Option<N> {
        let mut kinds = Vec::new();
        let mut at = from;
        while at < to {
            kinds.push(self.pieces[at].parent);
            at = self.partners[at].max(at) + 1;
        }
        let order = [N::Choice, N::Or, N::And, N::Sum, N::Product];
        order.into_iter().find(|kind| kinds.contains(kind))
    }
}

/// The token begins a new line of a long expression whose weakest operator is of `kind`.
fn splits(piece: &Piece, kind: N) -> bool {
    piece.parent == kind && piece.kind != T::If
}

/// Whether a space stands between two tokens.
fn space_between(left: &Piece, right: &Piece) -> bool {
    let glued = matches!(
        left.kind,
        T::LParen | T::LBracket | T::LBrace | T::Dot | T::At | T::TextOpen | T::TextMid
    ) || left.kind == T::Minus && left.parent == N::Negate
        || right.kind.closes()
        || matches!(
            right.kind,
            T::Comma | T::Colon | T::Dot | T::TextMid | T::TextClose | T::Format
        )
        || matches!(right.kind, T::LParen | T::LBracket) && touches(left, right);
    !glued
}

/// An opening bracket that belongs to the name before it: `f(`, `a[`, `List[`.
fn touches(left: &Piece, right: &Piece) -> bool {
    match right.parent {
        // `test "a title" (a: int)`
        N::Params => left.kind != T::Text,
        N::Paren | N::List | N::ImportNames => false,
        _ => true,
    }
}
