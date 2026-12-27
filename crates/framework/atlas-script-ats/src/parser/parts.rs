//! What stands inside a component or a struct (grammar section 3).

use super::Parser;
use crate::syntax::NodeKind as N;
use crate::token::TokenKind as T;

impl Parser<'_> {
    /// A part begins with a word that is a plain name elsewhere.
    pub(super) fn at_part(&self) -> bool {
        self.at_name("uses") && matches!(self.nth(1), T::Var | T::Name)
            || self.at_modifier() && self.nth(1) == T::On
    }

    /// `restart` or `queue`, which stand before `on`.
    fn at_modifier(&self) -> bool {
        self.at_name("restart") || self.at_name("queue")
    }

    /// A line of a component.
    pub(super) fn part(&mut self) {
        let mark = self.mark();
        let first = self.token(0).start;
        let docs = self.docs();
        let attributes = self.attributes();
        match self.nth(0) {
            T::Pass if !docs && !attributes => {
                self.leaf(N::Pass);
                self.line_end();
            }
            T::Pub if self.nth(1) == T::Func => {
                self.misplaced("before a function of a component");
                self.start_at(mark, N::Func);
                self.bump();
                self.bump();
                self.function();
                self.finish();
            }
            T::Pub | T::Export | T::Var => {
                self.start_at(mark, N::Variable);
                self.variable();
                self.finish();
            }
            T::Func => {
                self.start_at(mark, N::Func);
                self.bump();
                self.function();
                self.finish();
            }
            T::On => self.handler(mark),
            T::Name if self.at_modifier() && self.nth(1) == T::On => self.handler(mark),
            T::Name if self.at_part() => {
                self.start_at(mark, N::Uses);
                self.bump();
                self.eat(T::Var);
                self.name("what it uses");
                if self.expect(T::Colon, "`:`") {
                    self.capital("a component");
                }
                self.line_end();
                self.finish();
            }
            _ if docs && !attributes && self.at_end() => self.say_loose_docs(first),
            _ => {
                self.expected("a field, a handler or a function");
                self.skip_line();
                self.eat(T::Newline);
            }
        }
    }

    /// A field of a component. Without a first value it needs a type.
    fn variable(&mut self) {
        if !self.at(T::Var) {
            self.bump();
        }
        if self.expect(T::Var, "`var`") {
            self.name("a field");
            let typed = self.eat(T::Colon);
            if typed {
                self.a_type();
            }
            if self.eat(T::Assign) {
                self.expression();
            } else if !typed {
                self.expected("`=` and a value, or `:` and a type");
            }
        }
        self.line_end();
    }

    fn handler(&mut self, mark: super::Mark) {
        self.start_at(mark, N::Handler);
        if !self.at(T::On) {
            self.bump();
        }
        self.bump();
        let alone = self.nth(1) != T::Dot;
        if self.at(T::Stop) || self.at_name("start") && alone {
            self.bump();
        } else if self.at_name("tick") && alone {
            self.bump();
            self.every();
        } else {
            if self.at_name("any") && alone {
                self.bump();
            }
            self.event_name();
        }
        self.body();
        self.finish();
    }

    /// An event with the name that takes it: `combat.Damaged(hit)`.
    fn event_name(&mut self) {
        if !matches!(self.nth(0), T::Name | T::Capital) {
            self.expected("`start`, `tick`, `stop` or an event");
        } else if !self.words() {
            self.expected("an event, which begins with a capital");
        }
        if self.at(T::LParen) {
            self.start(N::Binding);
            self.bump();
            self.name("the event");
            self.eat(T::Comma);
            self.close(T::RParen, false);
            self.finish();
        }
    }

    /// A line of a struct.
    pub(super) fn member(&mut self) {
        let mark = self.mark();
        let first = self.token(0).start;
        let docs = self.docs();
        let attributes = self.attributes();
        if self.at(T::Pass) && !docs && !attributes {
            self.leaf(N::Pass);
            self.line_end();
        } else if self.at(T::Func) || self.at(T::Var) && self.nth(1) == T::Func {
            self.start_at(mark, N::Func);
            self.eat(T::Var);
            self.bump();
            self.function();
            self.finish();
        } else if docs && !attributes && self.at_end() {
            self.say_loose_docs(first);
        } else {
            self.start_at(mark, N::Field);
            self.name("a field");
            if self.expect(T::Colon, "`:` and a type") {
                self.a_type();
                if self.eat(T::Assign) {
                    self.expression();
                }
            }
            self.line_end();
            self.finish();
        }
    }
}
