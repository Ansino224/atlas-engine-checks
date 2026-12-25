//! Statements (grammar section 5).

use super::Parser;
use crate::syntax::NodeKind as N;
use crate::token::TokenKind as T;

impl Parser<'_> {
    /// `{ ... }`.
    pub(super) fn block(&mut self) {
        if !self.at(T::LBrace) {
            self.expected("`{`");
            return;
        }
        if !self.enter() {
            return;
        }
        self.start(N::Block);
        let open = self.pos;
        self.bump();
        loop {
            if self.at(T::RBrace) || self.at_eof() {
                break;
            }
            let before = self.pos;
            self.statement_or_var();
            if self.pos == before {
                self.skip_unexpected("a statement");
            }
        }
        self.expect_close(T::RBrace, "`}`", open);
        self.finish();
        self.leave();
    }

    /// A type followed by a name, or a metadata block, starts a declaration; anything else is
    /// a statement.
    fn is_var(&self) -> bool {
        self.at(T::LBracket)
            || self.can_start_type()
                && self
                    .scan_type(self.pos, 0)
                    .is_some_and(|end| self.kind_at(end) == T::Ident)
    }

    fn statement_or_var(&mut self) {
        if self.is_var() {
            self.var();
        } else {
            self.statement();
        }
    }

    fn statement(&mut self) {
        if !self.enter() {
            return;
        }
        match self.nth(0) {
            T::If => {
                self.start(N::If);
                self.bump();
                self.condition_in_parens();
                self.statement();
                if self.eat(T::Else) {
                    self.statement();
                }
                self.finish();
            }
            T::For => self.for_statement(),
            T::While => {
                self.start(N::While);
                self.bump();
                self.condition_in_parens();
                self.statement();
                self.finish();
            }
            T::Do => {
                self.start(N::DoWhile);
                self.bump();
                self.statement();
                self.expect(T::While, "`while`");
                self.condition_in_parens();
                self.expect(T::Semi, "`;`");
                self.finish();
            }
            T::Switch => self.switch(),
            T::Return => {
                self.start(N::Return);
                self.bump();
                if !self.at(T::Semi) {
                    self.assign();
                }
                self.expect(T::Semi, "`;`");
                self.finish();
            }
            T::Break | T::Continue => {
                self.start(if self.at(T::Break) {
                    N::Break
                } else {
                    N::Continue
                });
                self.bump();
                self.expect(T::Semi, "`;`");
                self.finish();
            }
            T::Try => {
                self.start(N::Try);
                self.bump();
                self.block();
                self.expect(T::Catch, "`catch`");
                self.block();
                self.finish();
            }
            T::LBrace => self.block(),
            _ if self.at(T::Semi) || self.can_start_expression() => self.expression_statement(),
            _ => self.skip_unexpected("a statement"),
        }
        self.leave();
    }

    /// `( ASSIGN )` after `if`, `while` and `switch`.
    fn condition_in_parens(&mut self) {
        let open = self.pos;
        if self.expect(T::LParen, "`(`") {
            self.assign();
            self.expect_close(T::RParen, "`)`", open);
        }
    }

    fn expression_statement(&mut self) {
        self.start(N::ExprStat);
        if !self.at(T::Semi) {
            self.assign();
        }
        self.expect(T::Semi, "`;`");
        self.finish();
    }

    fn for_statement(&mut self) {
        self.start(N::For);
        self.bump();
        let open = self.pos;
        if self.expect(T::LParen, "`(`") {
            if self.is_var() {
                self.var();
            } else {
                self.expression_statement();
            }
            self.expression_statement();
            if !self.at(T::RParen) {
                self.assign();
                while self.eat(T::Comma) {
                    self.assign();
                }
            }
            self.expect_close(T::RParen, "`)`", open);
        }
        self.statement();
        self.finish();
    }

    fn switch(&mut self) {
        self.start(N::Switch);
        self.bump();
        self.condition_in_parens();
        let open = self.pos;
        if self.expect(T::LBrace, "`{`") {
            loop {
                if self.at(T::Case) || self.at(T::Default) {
                    self.case();
                } else if self.at(T::RBrace) || self.at_eof() {
                    break;
                } else {
                    self.skip_unexpected("a switch case");
                }
            }
            self.expect_close(T::RBrace, "`}`", open);
        }
        self.finish();
    }

    fn case(&mut self) {
        self.start(N::Case);
        if self.eat(T::Case) {
            self.binary(0);
        } else {
            self.bump();
        }
        self.expect(T::Colon, "`:`");
        loop {
            if matches!(self.nth(0), T::Case | T::Default | T::RBrace | T::Eof) {
                break;
            }
            let before = self.pos;
            self.statement_or_var();
            if self.pos == before {
                self.skip_unexpected("a statement");
            }
        }
        self.finish();
    }
}
