//! Declaration roots: parts of an interface that are declared again on their own, each only when
//! something it read changed.
//!
//! The input key of a root is not written by hand, it is what the root read while it declared:
//!
//! - the values of the model, each in a [`Watched`] cell: a read of the cell is seen, and so is
//!   every change of it;
//! - the answers of the tree of the last frame ([`Seen`]): a rectangle, a scroll offset, the
//!   theme. They are asked again before the next declaration and compared.
//!
//! So a root cannot forget an input it reads through these two. What remains is a value that is in
//! neither: the cells of a model are listed by taking the model apart field by field with no `..`
//! ([`Model::inputs`]), and a new field does not compile until it is listed or named as not shown.
//!
//! An app keeps one [`Root`] for what it declares whole and one for each part, and answers
//! [`UiApp::declare_if_changed`](crate::UiApp::declare_if_changed) and
//! [`UiApp::declare_parts`](crate::UiApp::declare_parts) with those that are
//! [stale](Root::stale).

use std::cell::{Cell, RefCell};
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

use atlas_ui::layout::Rect;
use atlas_ui::{LocalKey, StyleContext, UiNode, UiTree, WidgetKey};

/// One state of a cell: a copy equals it until the cell changes. The copy keeps its address
/// taken, so a later state never has the same one.
#[derive(Clone, Debug, Default)]
pub struct Mark(Arc<()>);

impl PartialEq for Mark {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// A value of a model whose reads and changes are seen. It reads as the value; taking it mutably
/// counts as a change, whatever is done with it ([`Watched::assign`] and [`Watched::change_if`] know
/// better).
#[derive(Default)]
pub struct Watched<T> {
    value: T,
    mark: Mark,
    read: Cell<bool>,
}

impl<T> Watched<T> {
    /// A cell that holds `value`.
    #[must_use]
    pub fn new(value: T) -> Self {
        Self {
            value,
            mark: Mark::default(),
            read: Cell::new(false),
        }
    }

    /// Replaces the value; a change only when the new one differs.
    pub fn assign(&mut self, value: T)
    where
        T: PartialEq,
    {
        if self.value != value {
            self.value = value;
            self.touch();
        }
    }

    /// Runs `work` on the value and counts it as a change when `changed` says so of its result:
    /// the work of every frame, which most often changes nothing.
    pub fn change_if<R>(
        &mut self,
        work: impl FnOnce(&mut T) -> R,
        changed: impl FnOnce(&R) -> bool,
    ) -> R {
        let result = work(&mut self.value);
        if changed(&result) {
            self.touch();
        }
        result
    }

    /// Counts as a change: every root that read the value declares again.
    pub fn touch(&mut self) {
        // With no copy of the mark nobody read this state.
        if Arc::strong_count(&self.mark.0) > 1 {
            self.mark = Mark::default();
        }
    }
}

impl<T> Deref for Watched<T> {
    type Target = T;

    fn deref(&self) -> &T {
        self.read.set(true);
        &self.value
    }
}

impl<T> DerefMut for Watched<T> {
    fn deref_mut(&mut self) -> &mut T {
        self.touch();
        &mut self.value
    }
}

impl<T> From<T> for Watched<T> {
    fn from(value: T) -> Self {
        Self::new(value)
    }
}

/// The copy is another cell: nothing has read it.
impl<T: Clone> Clone for Watched<T> {
    fn clone(&self) -> Self {
        Self::new(self.value.clone())
    }
}

impl<T: std::fmt::Debug> std::fmt::Debug for Watched<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.value.fmt(f)
    }
}

/// A [`Watched`] cell without its type.
pub trait Input {
    /// Whether it was read since the last call.
    fn take_read(&self) -> bool;
    /// Its state now.
    fn mark(&self) -> &Mark;
}

impl<T> Input for Watched<T> {
    fn take_read(&self) -> bool {
        self.read.replace(false)
    }

    fn mark(&self) -> &Mark {
        &self.mark
    }
}

/// What declarations read: the cells of a model.
pub trait Model {
    /// Gives every cell to `each`, always in the same order. Take the model apart with no `..`,
    /// so a new field has to be given here or named as not shown.
    fn inputs(&self, each: &mut dyn FnMut(&dyn Input));
}

impl<M: Model + ?Sized> Model for &M {
    fn inputs(&self, each: &mut dyn FnMut(&dyn Input)) {
        (**self).inputs(each);
    }
}

impl<M: Model> Model for [M] {
    fn inputs(&self, each: &mut dyn FnMut(&dyn Input)) {
        for m in self {
            m.inputs(each);
        }
    }
}

/// A question to the tree and the answer it gave.
#[derive(Clone, Debug, PartialEq)]
enum Asked {
    Root(Option<UiNode>),
    Find(WidgetKey, Option<UiNode>),
    Child(UiNode, LocalKey, Option<UiNode>),
    Parent(UiNode, Option<UiNode>),
    Rect(UiNode, Option<Rect>),
    Size(UiNode, Option<[f32; 2]>),
    AbsRect(UiNode, Option<Rect>),
    Scroll(UiNode, Option<[f32; 2]>),
    Style(u64),
}

fn size_of(tree: &UiTree, of: UiNode) -> Option<[f32; 2]> {
    tree.layout_rect(of).map(|r| [r.w, r.h])
}

fn child_of(tree: &UiTree, of: UiNode, key: LocalKey) -> Option<UiNode> {
    tree.children(of).find(|c| tree.local_key(*c) == Some(key))
}

impl Asked {
    /// Whether the tree gives another answer now.
    fn moved(&self, tree: &UiTree) -> bool {
        match self {
            Self::Root(was) => tree.root() != *was,
            Self::Find(key, was) => tree.find(*key) != *was,
            Self::Child(of, key, was) => child_of(tree, *of, *key) != *was,
            Self::Parent(of, was) => tree.parent(*of) != *was,
            Self::Rect(of, was) => tree.layout_rect(*of) != *was,
            Self::Size(of, was) => size_of(tree, *of) != *was,
            Self::AbsRect(of, was) => tree.layout_abs_rect(*of) != *was,
            Self::Scroll(of, was) => tree.scroll_offset(*of) != *was,
            Self::Style(was) => tree.style_context().version() != *was,
        }
    }
}

/// The tree of the last frame and the clock, as a root sees them while it declares: every
/// question is kept with its answer.
#[derive(Debug)]
pub struct Seen<'a> {
    tree: &'a UiTree,
    time_ms: u64,
    asked: RefCell<Vec<Asked>>,
    timed: Cell<bool>,
}

impl<'a> Seen<'a> {
    /// The tree and the input clock, nothing asked yet.
    #[must_use]
    pub fn new(tree: &'a UiTree, time_ms: u64) -> Self {
        Self {
            tree,
            time_ms,
            asked: RefCell::default(),
            timed: Cell::new(false),
        }
    }

    fn keep(&self, asked: Asked) {
        let mut all = self.asked.borrow_mut();
        if !all.contains(&asked) {
            all.push(asked);
        }
    }

    /// The root of the tree.
    #[must_use]
    pub fn root(&self) -> Option<UiNode> {
        let found = self.tree.root();
        self.keep(Asked::Root(found));
        found
    }

    /// The node with a key.
    #[must_use]
    pub fn find(&self, key: WidgetKey) -> Option<UiNode> {
        let found = self.tree.find(key);
        self.keep(Asked::Find(key, found));
        found
    }

    /// The child of `of` with a local key.
    #[must_use]
    pub fn child(&self, of: UiNode, key: LocalKey) -> Option<UiNode> {
        let found = child_of(self.tree, of, key);
        self.keep(Asked::Child(of, key, found));
        found
    }

    /// The node at a path of names under `from`.
    #[must_use]
    pub fn at(&self, from: UiNode, path: &[&str]) -> Option<UiNode> {
        path.iter()
            .try_fold(from, |n, name| self.child(n, LocalKey::named(name)))
    }

    /// The parent of a node.
    #[must_use]
    pub fn parent(&self, of: UiNode) -> Option<UiNode> {
        let found = self.tree.parent(of);
        self.keep(Asked::Parent(of, found));
        found
    }

    /// The rectangle of a node in its parent ([`UiTree::layout_rect`]).
    #[must_use]
    pub fn layout_rect(&self, of: UiNode) -> Option<Rect> {
        let rect = self.tree.layout_rect(of);
        self.keep(Asked::Rect(of, rect));
        rect
    }

    /// The width and the height of a node: no change when it only moves.
    #[must_use]
    pub fn size(&self, of: UiNode) -> Option<[f32; 2]> {
        let size = size_of(self.tree, of);
        self.keep(Asked::Size(of, size));
        size
    }

    /// The rectangle of a node on the surface ([`UiTree::layout_abs_rect`]).
    #[must_use]
    pub fn layout_abs_rect(&self, of: UiNode) -> Option<Rect> {
        let rect = self.tree.layout_abs_rect(of);
        self.keep(Asked::AbsRect(of, rect));
        rect
    }

    /// How far a node is scrolled ([`UiTree::scroll_offset`]).
    #[must_use]
    pub fn scroll_offset(&self, of: UiNode) -> Option<[f32; 2]> {
        let offset = self.tree.scroll_offset(of);
        self.keep(Asked::Scroll(of, offset));
        offset
    }

    /// The theme and the density.
    #[must_use]
    pub fn style_context(&self) -> &'a StyleContext {
        let style = self.tree.style_context();
        self.keep(Asked::Style(style.version()));
        style
    }

    /// The input clock in milliseconds. A root that reads it is declared in every frame there is
    /// (the app asks for the frames), so it is read only while something moves by itself.
    #[must_use]
    pub fn time_ms(&self) -> u64 {
        self.timed.set(true);
        self.time_ms
    }
}

/// One declaration root: what its last declaration read.
#[derive(Debug, Default)]
pub struct Root {
    /// Whether it was declared since it was made or marked.
    fresh: bool,
    /// Its last declaration showed a change of the model: it is declared once more over the layout
    /// of that change, for what its owner keeps from one declaration to the next. After a change of
    /// the layout alone the answers of the tree say whether there is another.
    again: bool,
    /// The cells it read, by their place in the model.
    cells: Vec<(usize, Mark)>,
    asked: Vec<Asked>,
    /// It read the clock: no frame has the answer of the one before.
    timed: bool,
    declared: u64,
}

impl Root {
    /// Makes it stale: something it shows changed that is in no cell (its owner's own state).
    pub fn mark(&mut self) {
        self.fresh = false;
    }

    /// Says that its owner keeps nothing from one declaration to the next that the layout could
    /// change: the declaration just made shows its change whole, and is not made once more.
    pub fn settle(&mut self) {
        self.again = false;
    }

    /// How many times it was declared.
    #[must_use]
    pub fn declared(&self) -> u64 {
        self.declared
    }

    /// Whether what it read of the model changed.
    fn changed(&self, model: &dyn Model) -> bool {
        if !self.fresh {
            return true;
        }
        let mut left = self.cells.iter().peekable();
        let (mut at, mut same) = (0, true);
        model.inputs(&mut |cell| {
            if let Some((_, mark)) = left.next_if(|(i, _)| *i == at) {
                same &= mark == cell.mark();
            }
            at += 1;
        });
        // A cell that is gone was read.
        !same || left.next().is_some()
    }

    /// Whether it has to be declared: it never was, something it read changed, or its last
    /// declaration showed a change (a list reads its viewport from the layout that frame made).
    /// `model` is the one of its declaration.
    #[must_use]
    pub fn stale(&self, model: &dyn Model, tree: &UiTree) -> bool {
        self.timed || self.unsettled(model, tree)
    }

    /// [`Root::stale`] but for the clock: whether it waits for a frame that nothing else asks for
    /// (after the layout of a frame, the next one has to come at once).
    #[must_use]
    pub fn unsettled(&self, model: &dyn Model, tree: &UiTree) -> bool {
        self.again || self.changed(model) || self.asked.iter().any(|a| a.moved(tree))
    }

    /// Declares it with `work` and keeps what that read of `model` and of the tree. Declarations
    /// do not nest: what `work` reads is this root's.
    pub fn declare<T>(
        &mut self,
        model: &dyn Model,
        tree: &UiTree,
        time_ms: u64,
        work: impl FnOnce(&Seen<'_>) -> T,
    ) -> T {
        self.again = self.changed(model);
        model.inputs(&mut |cell| {
            cell.take_read();
        });
        let seen = Seen::new(tree, time_ms);
        let result = work(&seen);
        self.timed = seen.timed.get();
        self.asked = seen.asked.into_inner();
        self.cells.clear();
        let mut at = 0;
        model.inputs(&mut |cell| {
            if cell.take_read() {
                self.cells.push((at, cell.mark().clone()));
            }
            at += 1;
        });
        self.fresh = true;
        self.declared += 1;
        result
    }
}
