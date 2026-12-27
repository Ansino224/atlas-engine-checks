//! Types and patterns (grammar sections 4 and 5).

use super::Parser;
use crate::syntax::NodeKind as N;
use crate::token::TokenKind as T;

impl Parser<'_> {
    /// A type that is kept, returned or passed; a function is a type of a parameter only.
    pub(super) fn a_type(&mut self) {
        self.type_or(false);
    }

    pub(super) fn type_of_parameter(&mut self) {
        self.type_or(true);
    }

    fn type_or(&mut self, function: bool) {
        if !self.enter() {
            return;
        }
        self.start(N::Type);
        loop {
            match self.nth(0) {
                T::None => self.bump(),
                T::Func => {
                    if !function {
                        self.misplaced("here: only a parameter can be a function");
                    }
                    self.function_type();
                }
                T::Name | T::Capital => self.type_name(),
                _ => self.expected("a type"),
            }
            if !self.eat(T::Or) {
                break;
            }
        }
        self.finish();
        self.leave();
    }

    fn function_type(&mut self) {
        self.start(N::FuncType);
        self.bump();
        if self.at(T::LParen) {
            self.bump();
            while !self.at(T::RParen) {
                let before = self.pos;
                self.a_type();
                if !self.eat(T::Comma) || self.pos == before {
                    break;
                }
            }
            self.close(T::RParen, true);
        } else {
            self.expected("`(`");
        }
        if self.eat(T::Arrow) {
            self.a_type();
        }
        self.finish();
    }

    fn type_name(&mut self) {
        self.start(N::TypeName);
        self.words();
        if self.at(T::LBracket) {
            self.group(N::TypeArgs, true, Self::type_argument);
        }
        self.finish();
    }

    fn type_argument(&mut self) {
        if self.at(T::Int) {
            self.leaf(N::Literal);
        } else {
            self.a_type();
        }
    }

    /// Names with points between them. `true` when the last one begins with a capital.
    pub(super) fn words(&mut self) -> bool {
        loop {
            let capital = self.at(T::Capital);
            if !capital && !self.at(T::Name) {
                self.expected("a name");
                return false;
            }
            self.bump();
            if !self.eat(T::Dot) {
                return capital;
            }
        }
    }

    /// What `match` and `is` compare with: a case with the names that take its data, or a value.
    pub(super) fn pattern(&mut self) {
        self.start(N::Pattern);
        match self.nth(0) {
            T::Int | T::Text | T::Duration | T::True | T::False | T::None => self.bump(),
            T::Name | T::Capital => {
                if !self.words() {
                    self.expected("a case, which begins with a capital");
                } else if self.at(T::LParen) {
                    self.group(N::Binding, true, |p| p.name("what the case holds"));
                }
            }
            _ => self.expected("a case, a whole number, a text or a time"),
        }
        self.finish();
    }

    /// What stands after `is`: a pattern or a type.
    pub(super) fn pattern_or_type(&mut self) {
        let small = self.at(T::Name) && self.nth(1) != T::Dot;
        let mut words = 0;
        while matches!(self.nth(words), T::Name | T::Capital | T::Dot) {
            words += 1;
        }
        if small || self.nth(words) == T::LBracket {
            self.type_name();
        } else {
            self.pattern();
        }
    }
}
