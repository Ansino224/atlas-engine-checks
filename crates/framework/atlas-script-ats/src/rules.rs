//! The rules of structure that the grammar page states beside the productions (sections 5 and 6),
//! checked over the tree.

use crate::errors::{ARGUMENT_ORDER, MIXED_WAIT, MUST_LEAVE, NEVER_RUNS, OUTSIDE_LOOP};
use crate::parser::Said;
use crate::syntax::{Node, NodeKind as N};
use crate::token::TokenKind as T;

/// Checks a node and everything inside; `looped` says that a loop is around it.
pub(crate) fn check(node: &Node, text: &str, looped: bool, said: &mut Said) {
    let looped = looped || matches!(node.kind, N::While | N::For);
    match node.kind {
        N::Block => never_runs(node, text, said),
        N::Let | N::Var => must_leave(node, text, said),
        N::Args => order(node, said),
        N::Wait => mixed_wait(node, said),
        N::Stop | N::Skip if !looped => {
            let word = ("word", quoted(node, text));
            said.say(&OUTSIDE_LOOP, &[word], node.start, node.end);
        }
        _ => {}
    }
    for inner in node.nodes() {
        check(inner, text, looped, said);
    }
}

fn quoted(node: &Node, text: &str) -> String {
    let word = node.tokens().next().map(|t| t.start..t.end);
    format!("`{}`", word.and_then(|range| text.get(range)).unwrap_or(""))
}

fn leaves_at_once(kind: N) -> bool {
    matches!(kind, N::Return | N::Fail | N::Stop | N::Skip)
}

fn never_runs(block: &Node, text: &str, said: &mut Said) {
    let mut lines = block.nodes();
    if let Some(leaving) = lines.find(|line| leaves_at_once(line.kind)) {
        if let Some(next) = lines.next() {
            let word = ("word", quoted(leaving, text));
            said.say(&NEVER_RUNS, &[word], next.start, next.end);
        }
    }
}

/// `let door = find("Door") else:` and lines that go on without a door.
fn must_leave(binding: &Node, text: &str, said: &mut Said) {
    let block = binding
        .child(N::Instead)
        .and_then(|instead| instead.child(N::Block));
    if block.is_none_or(leaves) {
        return;
    }
    let name = binding
        .tokens()
        .nth(1)
        .and_then(|t| text.get(t.start..t.end));
    let name = ("name", format!("`{}`", name.unwrap_or("")));
    if let Some(word) = binding.child(N::Instead).and_then(|i| i.token(T::Else)) {
        said.say(&MUST_LEAVE, &[name], word.start, word.end);
    }
}

/// Whether every way through the block ends in a word that leaves.
fn leaves(block: &Node) -> bool {
    let Some(last) = block.nodes().next_back() else {
        return false;
    };
    match last.kind {
        // A line with an error has its own message.
        N::Error => true,
        N::If => {
            last.token(T::Else).is_some() && last.nodes().filter(|n| n.kind == N::Block).all(leaves)
        }
        N::Match => last.child(N::Block).is_some_and(|arms| {
            arms.nodes()
                .filter(|arm| arm.kind == N::Arm)
                .all(|arm| arm.child(N::Block).is_some_and(leaves))
        }),
        kind => leaves_at_once(kind),
    }
}

fn order(args: &Node, said: &mut Said) {
    let named = |argument: &&Node| argument.token(T::Colon).is_some();
    let mut after = args
        .nodes()
        .filter(|n| n.kind == N::Argument)
        .skip_while(|a| !named(a));
    if let Some(argument) = after.find(|a| !named(a)) {
        said.say(&ARGUMENT_ORDER, &[], argument.start, argument.end);
    }
}

/// `wait a() and b() or c()`. After `until` the words join conditions, and after `for` events.
fn mixed_wait(wait: &Node, said: &mut Said) {
    let plain = wait.tokens().count() == 1;
    let both = wait.child(N::Or).and_then(|or| or.child(N::And));
    if let (true, Some(and)) = (plain, both) {
        said.say(&MIXED_WAIT, &[], and.start, and.end);
    }
}
