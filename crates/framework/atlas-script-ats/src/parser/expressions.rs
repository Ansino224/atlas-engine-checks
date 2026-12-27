//! Expressions (grammar section 6). Operators of one level that follow each other make one node.

use atlas_core::Applicability;

use super::Parser;
use crate::errors::{COMPARED_TWICE, EQUALS_STORES};
use crate::syntax::NodeKind as N;
use crate::token::{Token, TokenKind as T};

impl Parser<'_> {
    pub(super) fn expression(&mut self) {
        if !self.enter() {
            return;
        }
        match self.nth(0) {
            T::If => {
                self.start(N::Choice);
                self.bump();
                self.expression();
                if self.expect(T::Then, "`then`") {
                    self.expression();
                    if self.expect(T::Else, "`else`") {
                        self.expression();
                    }
                }
                self.finish();
            }
            T::Func => {
                self.start(N::Lambda);
                self.bump();
                if self.at(T::LParen) {
                    self.group(N::LambdaParams, false, |p| p.name("a parameter"));
                } else {
                    self.expected("`(`");
                }
                if self.expect(T::Colon, "`:`") {
                    self.expression();
                }
                self.finish();
            }
            _ => self.either(),
        }
        self.leave();
    }

    /// A `bool` that decides: `=` in it is the mistake of a missing `=`.
    pub(super) fn condition(&mut self) {
        let from = self.token(0).start;
        self.expression();
        let sign = self.token(0);
        if !self.at(T::Assign) {
            return;
        }
        let left = self
            .text
            .get(from..self.last_end())
            .unwrap_or("")
            .to_owned();
        self.bump();
        let right = self.token(0).start;
        self.expression();
        let right = self.text.get(right..self.last_end()).unwrap_or("");
        let args = [("instead", quoted(&format!("{left} == {right}"), "`==`"))];
        let fix = self.said.fix(
            "Compare with `==`",
            Applicability::Safe,
            sign.start,
            sign.end,
            "==",
        );
        if let Some(d) = self.said.say(&EQUALS_STORES, &args, sign.start, sign.end) {
            d.fixes.push(fix);
        }
    }

    /// Operands of `next` with the operators that `here` accepts between them.
    fn chain(&mut self, kind: N, here: fn(T) -> bool, next: fn(&mut Self)) {
        let mark = self.mark();
        next(self);
        if !here(self.nth(0)) {
            return;
        }
        self.start_at(mark, kind);
        while here(self.nth(0)) {
            self.bump();
            next(self);
        }
        self.finish();
    }

    fn either(&mut self) {
        self.chain(
            N::Or,
            |t| t == T::Or,
            |p| {
                p.chain(N::And, |t| t == T::And, Self::denied);
            },
        );
    }

    /// `not` or `-` and what it applies to.
    fn prefixed(&mut self, kind: N, next: fn(&mut Self)) {
        if !self.enter() {
            return;
        }
        self.start(kind);
        self.bump();
        next(self);
        self.finish();
        self.leave();
    }

    fn denied(&mut self) {
        if self.at(T::Not) {
            self.prefixed(N::Not, Self::denied);
        } else {
            self.compared();
        }
    }

    fn compared(&mut self) {
        let first = self.token(0).start;
        let mark = self.mark();
        self.sum();
        if self.at(T::Is) {
            self.start_at(mark, N::IsTest);
            self.bump();
            self.eat(T::Not);
            self.pattern_or_type();
        } else if self.at_comparison() {
            self.start_at(mark, N::Compare);
        } else {
            return;
        }
        // The two operands of the last comparison: where the first starts, where the second does.
        let mut pair: Option<(usize, usize)> = None;
        let mut start = first;
        while self.at_comparison() {
            let sign = self.token(0);
            let end = self.last_end();
            if self.eat(T::Not) || self.at(T::In) {
                self.expect(T::In, "`in`");
            } else {
                self.bump();
            }
            let next = self.token(0).start;
            self.sum();
            if let Some(pair) = pair {
                self.compared_twice(pair, end, sign);
            }
            pair = Some((start, next));
            start = next;
        }
        self.finish();
    }

    fn at_comparison(&self) -> bool {
        self.nth(0).compares() || self.at(T::In) || self.at(T::Not) && self.nth(1) == T::In
    }

    /// `a < b < c`, just read: `a` and `b` start at `pair`, `b` ends at `end` and `sign` is the
    /// second comparison.
    fn compared_twice(&mut self, pair: (usize, usize), end: usize, sign: Token) {
        let code = |from, to| self.text.get(from..to).unwrap_or("");
        let middle = code(pair.1, end);
        let both = format!(
            "{} and {}",
            code(pair.0, end),
            code(pair.1, self.last_end())
        );
        let args = [(
            "instead",
            quoted(&both, "each comparison on its own, with `and` between them"),
        )];
        let how = Applicability::Maybe;
        let text = format!(" and {middle}");
        let fix = self.said.fix("Compare two at a time", how, end, end, &text);
        if let Some(d) = self.said.say(&COMPARED_TWICE, &args, sign.start, sign.end) {
            d.fixes.push(fix);
        }
    }

    fn sum(&mut self) {
        self.chain(
            N::Sum,
            |t| matches!(t, T::Plus | T::Minus),
            |p| {
                let here = |t| matches!(t, T::Star | T::Slash | T::Floor | T::Percent);
                p.chain(N::Product, here, Self::signed);
            },
        );
    }

    fn signed(&mut self) {
        if self.at(T::Minus) {
            self.prefixed(N::Negate, Self::signed);
        } else {
            self.postfix();
        }
    }

    /// A value with its members, calls and places.
    pub(super) fn postfix(&mut self) {
        let mark = self.mark();
        self.primary();
        if !matches!(self.nth(0), T::Dot | T::LParen | T::LBracket) {
            return;
        }
        self.start_at(mark, N::Postfix);
        loop {
            match self.nth(0) {
                T::Dot => {
                    self.start(N::Member);
                    self.bump();
                    if self.nth(0).is_word() {
                        self.bump();
                    } else {
                        self.expected("a name after the point");
                    }
                    self.finish();
                }
                T::LParen => self.group(N::Args, false, Self::argument),
                T::LBracket => self.one_in_brackets(N::Index),
                _ => break,
            }
        }
        self.finish();
    }

    /// A bracket with one expression inside.
    fn one_in_brackets(&mut self, kind: N) {
        self.start(kind);
        let close = self.nth(0).closer();
        self.bump();
        self.expression();
        self.close(close, false);
        self.finish();
    }

    pub(super) fn argument(&mut self) {
        self.start(N::Argument);
        if self.nth(0).is_word() && self.nth(1) == T::Colon {
            self.bump();
            self.bump();
        }
        self.expression();
        self.finish();
    }

    fn primary(&mut self) {
        match self.nth(0) {
            T::Int | T::Float | T::Duration | T::Angle | T::Text | T::True | T::False | T::None => {
                self.leaf(N::Literal);
            }
            T::Name | T::Capital => self.leaf(N::Name),
            T::TextOpen => self.template(),
            T::LParen => self.one_in_brackets(N::Paren),
            T::LBracket => self.group(N::List, false, Self::expression),
            T::LBrace => self.group(N::Map, false, |p| {
                p.start(N::Entry);
                p.expression();
                if p.expect(T::Colon, "`:`") {
                    p.expression();
                }
                p.finish();
            }),
            _ => self.expected("a value"),
        }
    }

    /// A text with values inside. When it has no end the lexer has said so.
    fn template(&mut self) {
        self.start(N::Template);
        self.bump();
        loop {
            self.expression();
            self.eat(T::Format);
            if !matches!(self.nth(0), T::TextMid | T::TextClose) {
                self.expected("the `}` of the value");
                while !self.at_end() && !matches!(self.nth(0), T::TextMid | T::TextClose) {
                    self.bump();
                }
            }
            if !self.eat(T::TextMid) {
                self.eat(T::TextClose);
                break;
            }
        }
        self.finish();
    }
}

/// Code for a message, or `instead` when it is too long to read there.
fn quoted(code: &str, instead: &str) -> String {
    if code.len() <= 60 && !code.contains('\n') {
        format!("`{code}`")
    } else {
        instead.to_owned()
    }
}
