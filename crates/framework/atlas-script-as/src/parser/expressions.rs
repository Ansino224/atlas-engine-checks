//! Types and expressions (grammar sections 4 and 6), and the look-ahead scanners that tell a
//! type from an expression without building anything.

use super::{starts_item_or_statement, Parser, MAX_DEPTH};
use crate::errors::UNEXPECTED;
use crate::syntax::NodeKind as N;
use crate::token::TokenKind as T;

/// Binding strength of a binary operator (grammar section 6), weakest first.
fn precedence(kind: T) -> Option<u8> {
    Some(match kind {
        T::PipePipe | T::Or => 1,
        T::CaretCaret | T::Xor => 2,
        T::AmpAmp | T::And => 3,
        T::Pipe => 4,
        T::Caret => 5,
        T::Amp => 6,
        T::EqEq | T::BangEq | T::Is | T::NotIs => 7,
        T::Lt | T::LtEq | T::Gt => 8,
        T::LtLt => 9,
        T::Plus | T::Minus => 10,
        T::Star | T::Slash | T::Percent => 11,
        T::StarStar => 12,
        _ => return None,
    })
}

// fixed: the precedence of `>=` (the comparisons) and of `>>`, `>>>` (the shifts)
const COMPARISON: u8 = 8;
// fixed: see above
const SHIFT: u8 = 9;
// fixed: `**`, the one right-associative binary operator
const POWER: u8 = 12;

/// An operator that starts with `>`, and its token count: `>`, `>=`; `>>`, `>>>`; `>>=`, `>>>=`.
enum Greater {
    Comparison(usize),
    Shift(usize),
    Assign(usize),
}

fn is_assign_op(kind: T) -> bool {
    matches!(
        kind,
        T::Eq
            | T::PlusEq
            | T::MinusEq
            | T::StarEq
            | T::SlashEq
            | T::PercentEq
            | T::StarStarEq
            | T::AmpEq
            | T::PipeEq
            | T::CaretEq
            | T::LtLtEq
    )
}

fn is_prefix_op(kind: T) -> bool {
    matches!(
        kind,
        T::Minus | T::Plus | T::Bang | T::Not | T::PlusPlus | T::MinusMinus | T::Tilde | T::At
    )
}

impl Parser<'_> {
    // ---- Look-ahead.

    /// The significant tokens at `i` and `i + 1` touch (no space between them).
    fn adjacent(&self, i: usize) -> bool {
        match (self.significant.get(i), self.significant.get(i + 1)) {
            (Some(&a), Some(&b)) => self.tokens[a].end == self.tokens[b].start,
            _ => false,
        }
    }

    /// The operator made of adjacent `>` (and `=`) tokens at `i`.
    fn greater_op(&self, i: usize) -> Greater {
        let mut n = 1;
        while n < 3 && self.kind_at(i + n) == T::Gt && self.adjacent(i + n - 1) {
            n += 1;
        }
        let eq = self.kind_at(i + n) == T::Eq && self.adjacent(i + n - 1);
        match (n, eq) {
            (1, false) => Greater::Comparison(1),
            (1, true) => Greater::Comparison(2),
            (_, true) => Greater::Assign(n + 1),
            (_, false) => Greater::Shift(n),
        }
    }

    pub(super) fn can_start_type(&self) -> bool {
        let kind = self.nth(0);
        matches!(
            kind,
            T::Const | T::ColonColon | T::Ident | T::Auto | T::Question
        ) || kind.is_primitive()
    }

    pub(super) fn can_start_expression(&self) -> bool {
        let kind = self.nth(0);
        is_prefix_op(kind)
            || matches!(
                kind,
                T::Ident
                    | T::ColonColon
                    | T::Number
                    | T::String
                    | T::True
                    | T::False
                    | T::Null
                    | T::Void
                    | T::LParen
                    | T::LBrace
                    | T::Cast
                    | T::Auto
            )
            || kind.is_primitive()
    }

    /// The end of a type starting at significant position `i`, if one starts there.
    pub(super) fn scan_type(&self, i: usize, depth: usize) -> Option<usize> {
        if depth > MAX_DEPTH {
            return None;
        }
        let mut i = i;
        if self.kind_at(i) == T::Const {
            i += 1;
        }
        if self.kind_at(i) == T::ColonColon {
            i += 1;
        }
        loop {
            let kind = self.kind_at(i);
            if !(matches!(kind, T::Ident | T::Auto | T::Question) || kind.is_primitive()) {
                return None;
            }
            i += 1;
            if kind == T::Ident && self.kind_at(i) == T::Lt {
                if let Some(end) = self.scan_template_args(i, depth + 1) {
                    i = end;
                }
            }
            if kind == T::Ident && self.kind_at(i) == T::ColonColon {
                i += 1;
                continue;
            }
            break;
        }
        loop {
            match self.kind_at(i) {
                T::LBracket if self.kind_at(i + 1) == T::RBracket => i += 2,
                T::At => {
                    i += 1;
                    if self.kind_at(i) == T::Const {
                        i += 1;
                    }
                }
                _ => return Some(i),
            }
        }
    }

    /// The end of `< TYPE {, TYPE} >` starting at `i`.
    fn scan_template_args(&self, i: usize, depth: usize) -> Option<usize> {
        let mut i = self.scan_type(i + 1, depth)?;
        while self.kind_at(i) == T::Comma {
            i = self.scan_type(i + 1, depth)?;
        }
        (self.kind_at(i) == T::Gt).then_some(i + 1)
    }

    /// The identifier at `i` (with template arguments) is followed by `::`.
    fn scope_segment_at(&self, i: usize) -> bool {
        if self.kind_at(i) != T::Ident {
            return false;
        }
        let mut j = i + 1;
        if self.kind_at(j) == T::Lt {
            match self.scan_template_args(j, 0) {
                Some(end) => j = end,
                None => return false,
            }
        }
        self.kind_at(j) == T::ColonColon
    }

    // ---- Types.

    pub(super) fn type_(&mut self) {
        if !self.enter() {
            return;
        }
        self.start(N::Type);
        self.eat(T::Const);
        if self.at(T::ColonColon) || self.scope_segment_at(self.pos) {
            self.scope();
        }
        let kind = self.nth(0);
        if matches!(kind, T::Ident | T::Auto | T::Question) || kind.is_primitive() {
            self.bump();
            if kind == T::Ident && self.at(T::Lt) {
                self.template_args();
            }
        } else {
            self.expected("a type");
        }
        loop {
            if self.at(T::LBracket) && self.nth(1) == T::RBracket {
                self.bump();
                self.bump();
            } else if self.eat(T::At) {
                self.eat(T::Const);
            } else {
                break;
            }
        }
        self.finish();
        self.leave();
    }

    /// `[::] { IDENT [TEMPLATEARGS] :: }`.
    fn scope(&mut self) {
        self.start(N::Scope);
        self.eat(T::ColonColon);
        while self.scope_segment_at(self.pos) {
            self.bump();
            if self.at(T::Lt) {
                self.template_args();
            }
            self.bump();
        }
        self.finish();
    }

    fn template_args(&mut self) {
        if !self.enter() {
            return;
        }
        self.start(N::TemplateArgs);
        self.bump();
        self.type_();
        while self.eat(T::Comma) {
            self.type_();
        }
        self.expect(T::Gt, "`>`");
        self.finish();
        self.leave();
    }

    // ---- Expressions.

    /// `CONDITION [ASSIGNOP ASSIGN]`.
    pub(super) fn assign(&mut self) {
        if !self.enter() {
            return;
        }
        let checkpoint = self.checkpoint();
        self.condition();
        let operator = if is_assign_op(self.nth(0)) {
            Some(1)
        } else if let (true, Greater::Assign(n)) = (self.at(T::Gt), self.greater_op(self.pos)) {
            Some(n)
        } else {
            None
        };
        if let Some(n) = operator {
            self.start_at(checkpoint, N::Assign);
            for _ in 0..n {
                self.bump();
            }
            self.assign();
            self.finish();
        }
        self.leave();
    }

    /// `EXPR ['?' ASSIGN ':' ASSIGN]`.
    fn condition(&mut self) {
        let checkpoint = self.checkpoint();
        self.binary(0);
        if self.at(T::Question) {
            self.start_at(checkpoint, N::Cond);
            self.bump();
            self.assign();
            self.expect(T::Colon, "`:`");
            self.assign();
            self.finish();
        }
    }

    /// The binary operator at the current token: (precedence, token count).
    fn binary_op(&self) -> Option<(u8, usize)> {
        let kind = self.nth(0);
        if kind == T::Gt {
            return match self.greater_op(self.pos) {
                Greater::Comparison(n) => Some((COMPARISON, n)),
                Greater::Shift(n) => Some((SHIFT, n)),
                Greater::Assign(_) => None,
            };
        }
        precedence(kind).map(|p| (p, 1))
    }

    /// Operands joined by binary operators of at least `min` precedence (precedence climbing:
    /// a run of equal operators is a loop, so only `**` recurses on its right side).
    pub(super) fn binary(&mut self, min: u8) {
        if !self.enter() {
            return;
        }
        let checkpoint = self.checkpoint();
        self.term();
        let mut wraps = 0;
        while let Some((level, tokens)) = self.binary_op() {
            if level < min {
                break;
            }
            wraps += 1;
            if self.depth + wraps >= MAX_DEPTH {
                self.too_deep();
                break;
            }
            self.start_at(checkpoint, N::Binary);
            for _ in 0..tokens {
                self.bump();
            }
            self.binary(if level == POWER { level } else { level + 1 });
            self.finish();
        }
        self.leave();
    }

    /// Prefix operators, a value and its postfix operators; or an initialiser list.
    fn term(&mut self) {
        if self.at(T::LBrace) {
            self.init_list();
            return;
        }
        let mut opened = 0;
        while is_prefix_op(self.nth(0)) {
            if !self.enter() {
                break;
            }
            self.start(N::Prefix);
            self.bump();
            opened += 1;
        }
        if opened == 0 || self.depth < MAX_DEPTH {
            self.postfix();
        }
        for _ in 0..opened {
            self.finish();
            self.leave();
        }
    }

    fn postfix(&mut self) {
        let checkpoint = self.checkpoint();
        self.value();
        let mut wraps = 0;
        loop {
            let kind = match self.nth(0) {
                T::Dot => N::Member,
                T::LBracket => N::Index,
                T::LParen => N::Call,
                T::PlusPlus | T::MinusMinus => N::Postfix,
                _ => break,
            };
            wraps += 1;
            if self.depth + wraps >= MAX_DEPTH {
                self.too_deep();
                break;
            }
            self.start_at(checkpoint, kind);
            match kind {
                N::Member => {
                    self.bump();
                    self.expect(T::Ident, "a member name");
                }
                N::Index => self.index(),
                N::Call => self.arg_list(),
                _ => self.bump(),
            }
            self.finish();
        }
    }

    fn index(&mut self) {
        let open = self.pos;
        self.bump();
        loop {
            if self.at(T::Ident) && self.nth(1) == T::Colon {
                self.bump();
                self.bump();
            }
            self.assign();
            if !self.eat(T::Comma) {
                break;
            }
        }
        self.expect_close(T::RBracket, "`]`", open);
    }

    fn value(&mut self) {
        match self.nth(0) {
            T::Number | T::True | T::False | T::Null | T::Void => {
                self.start(N::Literal);
                self.bump();
                self.finish();
            }
            T::String => {
                self.start(N::Literal);
                while self.eat(T::String) {}
                self.finish();
            }
            T::LParen => {
                self.start(N::Paren);
                let open = self.pos;
                self.bump();
                self.assign();
                self.expect_close(T::RParen, "`)`", open);
                self.finish();
            }
            T::Cast => {
                self.start(N::Cast);
                self.bump();
                self.expect(T::Lt, "`<`");
                self.type_();
                self.expect(T::Gt, "`>`");
                let open = self.pos;
                if self.expect(T::LParen, "`(`") {
                    self.assign();
                    self.expect_close(T::RParen, "`)`", open);
                }
                self.finish();
            }
            T::Ident if self.at_word("function") && self.nth(1) == T::LParen => self.lambda(),
            kind if kind.is_primitive() || kind == T::Auto => self.type_(),
            T::Ident | T::ColonColon => {
                // A type with template arguments before `(` is a construct call.
                let construct = self.scan_type(self.pos, 0).is_some_and(|end| {
                    self.kind_at(end) == T::LParen
                        && (self.pos..end).any(|i| self.kind_at(i) == T::Lt)
                });
                if construct {
                    self.type_();
                } else {
                    self.start(N::Name);
                    if self.at(T::ColonColon) || self.scope_segment_at(self.pos) {
                        self.scope();
                    }
                    self.expect(T::Ident, "a name");
                    self.finish();
                }
            }
            _ => self.missing_expression(),
        }
    }

    /// Reports a missing expression; a token that cannot end one is skipped with what follows.
    fn missing_expression(&mut self) {
        let ends = matches!(
            self.nth(0),
            T::Semi | T::RParen | T::RBracket | T::RBrace | T::Comma | T::Colon | T::Eof
        );
        if ends {
            self.expected("an expression");
            return;
        }
        let found = self.found();
        let (start, end) = self.current_span();
        let args = [("found", found), ("place", "an expression".to_owned())];
        let d = self.diagnostic(&UNEXPECTED, &args, start, end);
        self.report(d);
        // Skip to the end of the expression: a `;` or `,` outside brackets, the bracket that
        // closes an outer group, or a word that starts a statement. The `;` stays for the caller.
        self.start(N::Error);
        let mut balance = 0_usize;
        loop {
            let kind = self.nth(0);
            let closes = matches!(kind, T::RParen | T::RBracket | T::RBrace);
            if kind == T::Eof
                || (balance == 0 && (closes || matches!(kind, T::Semi | T::Comma)))
                || (balance == 0 && starts_item_or_statement(kind))
            {
                break;
            }
            if closes {
                balance -= 1;
            } else if matches!(kind, T::LParen | T::LBracket | T::LBrace) {
                balance += 1;
            }
            self.bump();
        }
        self.finish();
    }

    pub(super) fn arg_list(&mut self) {
        self.start(N::ArgList);
        let open = self.pos;
        self.bump();
        if !self.at(T::RParen) {
            loop {
                self.start(N::Arg);
                if self.at(T::Ident) && self.nth(1) == T::Colon {
                    self.bump();
                    self.bump();
                }
                self.assign();
                self.finish();
                if !self.eat(T::Comma) {
                    break;
                }
            }
        }
        self.expect_close(T::RParen, "`)`", open);
        self.finish();
    }

    pub(super) fn init_list(&mut self) {
        if !self.enter() {
            return;
        }
        self.start(N::InitList);
        let open = self.pos;
        self.bump();
        loop {
            if self.at(T::RBrace) || self.at_eof() {
                break;
            }
            if self.eat(T::Comma) {
                continue;
            }
            if self.at(T::LBrace) {
                self.init_list();
            } else {
                self.assign();
            }
            if !self.at(T::Comma) {
                break;
            }
        }
        self.expect_close(T::RBrace, "`}`", open);
        self.finish();
        self.leave();
    }

    fn lambda(&mut self) {
        self.start(N::Lambda);
        self.bump();
        let open = self.pos;
        self.bump();
        while self.can_start_type() {
            self.start(N::LambdaParam);
            let name_only = self.at(T::Ident) && matches!(self.nth(1), T::Comma | T::RParen);
            if !name_only {
                self.type_();
                self.type_modifier();
            }
            self.expect(T::Ident, "a parameter name");
            self.finish();
            if !self.eat(T::Comma) {
                break;
            }
        }
        self.expect_close(T::RParen, "`)`", open);
        self.block();
        self.finish();
    }
}
