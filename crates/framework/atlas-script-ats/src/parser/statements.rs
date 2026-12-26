//! Statements (grammar section 5).

use atlas_core::{Applicability, Span};

use super::Parser;
use crate::errors::{LOOSE_DOC, UNUSED_VALUE};
use crate::syntax::NodeKind as N;
use crate::token::TokenKind as T;

impl Parser<'_> {
    /// A block of statements, or one short statement on the line of the colon.
    pub(super) fn body(&mut self) {
        self.block(Self::statement, Some(Self::short));
    }

    pub(super) fn statement(&mut self) {
        match self.nth(0) {
            T::Doc => self.loose_docs(),
            T::If => {
                self.start(N::If);
                self.head_with_condition();
                while self.at(T::Elif) {
                    self.head_with_condition();
                }
                if self.eat(T::Else) {
                    self.body();
                }
                self.finish();
            }
            T::While => {
                self.start(N::While);
                self.head_with_condition();
                self.finish();
            }
            T::For => {
                self.start(N::For);
                self.bump();
                self.eat(T::Var);
                self.name("each item");
                if self.eat(T::Comma) {
                    self.name("each value");
                }
                if self.expect(T::In, "`in`") {
                    self.expression();
                }
                self.body();
                self.finish();
            }
            T::Match => {
                self.start(N::Match);
                self.bump();
                self.waiting_or_expression();
                self.block(Self::arm, None);
                self.finish();
            }
            T::Let | T::Var => {
                if !self.binding(true) {
                    self.line_end();
                }
            }
            T::Component | T::Struct | T::Enum | T::Const | T::Shared | T::Import => {
                self.misplaced("inside a function");
                self.declaration();
            }
            T::Func if self.nth(1) != T::LParen => {
                self.misplaced("inside a function");
                self.declaration();
            }
            T::On | T::Export | T::Pub => {
                self.misplaced("inside a function");
                self.part();
            }
            T::Elif | T::Else | T::At | T::In | T::Is | T::Then | T::And | T::Or => {
                self.misplaced("at the start of a line here");
                self.skip_line();
                self.line_end();
            }
            kind if kind.closes() => {
                self.misplaced("here: nothing is open");
                self.skip_line();
                self.line_end();
            }
            _ => {
                self.short();
                self.line_end();
            }
        }
    }

    /// `if`, `elif` or `while`, its condition and its block.
    fn head_with_condition(&mut self) {
        self.bump();
        self.condition();
        self.body();
    }

    /// Any line under a head that could not be read.
    pub(super) fn any_line(&mut self) {
        match self.nth(0) {
            T::Doc | T::At | T::On | T::Export | T::Pub | T::Func => self.part(),
            T::Name if self.at_part() => self.part(),
            _ => self.statement(),
        }
    }

    /// `##` lines with no declaration under them.
    fn loose_docs(&mut self) {
        let first = self.token(0).start;
        self.start(N::Error);
        while self.at(T::Doc) {
            self.bump();
            self.eat(T::Newline);
        }
        self.finish();
        self.say_loose_docs(first);
    }

    /// The `##` lines just taken, the first at `first`, describe nothing.
    pub(super) fn say_loose_docs(&mut self, first: usize) {
        let docs: Vec<_> = self.significant[..self.pos]
            .iter()
            .rev()
            .map(|&i| self.tokens[i])
            .take_while(|t| t.start >= first)
            .filter(|t| t.kind == T::Doc)
            .collect();
        let Some(last) = docs.first() else {
            return;
        };
        let mut fix = atlas_core::Fix::new("Make it a plain comment", Applicability::Safe);
        for doc in &docs {
            let text = self.text.get(doc.start..doc.end).unwrap_or("");
            let marks = text.len() - text.trim_start_matches('#').len();
            fix = fix.edit(
                Span::new(&self.said.file, doc.start, doc.start + marks),
                "#",
            );
        }
        if let Some(d) = self.said.say(&LOOSE_DOC, &[], last.start, last.end) {
            d.fixes.push(fix);
        }
    }

    fn arm(&mut self) {
        if self.at(T::Doc) {
            self.loose_docs();
            return;
        }
        self.start(N::Arm);
        if !self.eat(T::Else) {
            loop {
                self.pattern();
                if !self.eat(T::Comma) {
                    break;
                }
            }
        }
        self.body();
        self.finish();
    }

    /// `let` or `var`, a name and its value. `true` when the value is followed by the block for
    /// what is missing, which ends the line; only a statement of its own may have one.
    fn binding(&mut self, may_have_block: bool) -> bool {
        self.start(if self.at(T::Let) { N::Let } else { N::Var });
        self.bump();
        self.name("a value");
        if self.eat(T::Colon) {
            self.a_type();
        }
        if self.expect(T::Assign, "`=`") {
            self.value_without_else();
        }
        let block = self.at(T::Else)
            && (self.nth(1) == T::Colon || self.nth(1) == T::Name && self.nth(2) == T::Colon);
        if block && may_have_block {
            self.start(N::Instead);
            self.bump();
            self.eat(T::Name);
            self.body();
            self.finish();
        } else {
            self.instead();
        }
        self.finish();
        block && may_have_block
    }

    /// A value, with what to do when it is missing.
    fn value(&mut self) {
        self.value_without_else();
        self.instead();
    }

    fn value_without_else(&mut self) {
        let trying = self.at(T::Try);
        if trying {
            self.start(N::Try);
            self.bump();
        }
        self.waiting_or_expression();
        if trying {
            self.finish();
        }
    }

    fn instead(&mut self) {
        if !self.at(T::Else) {
            return;
        }
        self.start(N::Instead);
        self.bump();
        if matches!(self.nth(0), T::Return | T::Fail | T::Stop | T::Skip) {
            // `return a else return b else ...` nests as an expression does.
            if self.enter() {
                self.short();
                self.leave();
            }
        } else {
            self.expression();
        }
        self.finish();
    }

    fn waiting_or_expression(&mut self) {
        if self.at(T::Wait) {
            self.waiting();
        } else {
            self.expression();
        }
    }

    fn waiting(&mut self) {
        self.start(N::Wait);
        self.bump();
        let more = !matches!(
            self.nth(1),
            T::Newline | T::Colon | T::Else | T::Eof | T::Dot
        );
        if self.at_name("until") && more {
            self.bump();
            self.condition();
        } else if self.eat(T::For) {
            self.expression();
        } else if self.at_name("job") && matches!(self.nth(1), T::Name | T::Capital) {
            self.bump();
            self.postfix();
            if self.expect(T::In, "`in` and a time") {
                self.expression();
            }
        } else {
            self.expression();
        }
        self.finish();
    }

    /// A statement that fits on the line of a colon.
    pub(super) fn short(&mut self) {
        match self.nth(0) {
            T::Let | T::Var => {
                self.binding(false);
            }
            T::Return => {
                self.start(N::Return);
                self.bump();
                if !self.at_end() && !self.at(T::Else) {
                    self.value();
                }
                self.finish();
            }
            T::Fail => {
                self.start(N::Fail);
                self.bump();
                self.expression();
                self.finish();
            }
            T::Stop => self.leaf(N::Stop),
            T::Skip => self.leaf(N::Skip),
            T::Pass => self.leaf(N::Pass),
            T::Emit => {
                self.start(N::Emit);
                self.bump();
                self.expression();
                if self.at_name("to") {
                    self.bump();
                    self.expression();
                }
                self.finish();
            }
            T::Check => {
                self.start(N::Check);
                self.bump();
                self.condition();
                self.finish();
            }
            T::Require => {
                self.start(N::Require);
                self.bump();
                self.condition();
                if self.eat(T::Comma) {
                    self.expression();
                }
                self.finish();
            }
            T::Wait => self.waiting(),
            T::If | T::While | T::For | T::Match => {
                self.misplaced("on the line of another block: put it on the next line");
                self.skip_line();
            }
            T::Name
                if matches!(self.text_of(0), "start" | "restart")
                    && matches!(self.nth(1), T::Name | T::Capital) =>
            {
                self.start(N::Start);
                self.bump();
                self.postfix();
                self.finish();
            }
            _ => self.assignment_or_call(),
        }
    }

    fn assignment_or_call(&mut self) {
        let from = self.token(0).start;
        let mark = self.mark();
        self.expression();
        let place = matches!(self.last_node(), Some(N::Postfix | N::Name));
        if self.nth(0).assigns() {
            if !place {
                self.misplaced("after this: only a name, a field or a place in a list can change");
            }
            self.start_at(mark, N::Assign);
            self.bump();
            self.value();
            self.finish();
        } else if place {
            self.start_at(mark, N::Expression);
            self.finish();
        } else if self.at_end() {
            self.said
                .say(&UNUSED_VALUE, &[], from, self.last_end().max(from));
        }
    }
}
