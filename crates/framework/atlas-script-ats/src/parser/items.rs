//! The file and its declarations (grammar sections 1 and 3).

use super::Parser;
use crate::errors::OUTSIDE_FUNCTION;
use crate::syntax::NodeKind as N;
use crate::token::TokenKind as T;

impl Parser<'_> {
    /// `file` or `snippet`: a snippet may have statements, and imports in any place.
    pub(super) fn file(&mut self) {
        if self.eat(T::Header) {
            self.skip_line();
            self.eat(T::Newline);
            while self.at(T::Doc) && !self.after_empty_line() {
                self.bump();
                self.eat(T::Newline);
            }
        }
        while self.at(T::Import) {
            self.import();
        }
        // The lexer closes every block it opens, so this ends at the end of the text.
        while !self.at(T::Eof) {
            self.lines(if self.snippet {
                Self::snippet_line
            } else {
                Self::item
            });
            self.eat(T::Dedent);
        }
    }

    /// An empty line, or one with only a comment, stands before the current token.
    fn after_empty_line(&self) -> bool {
        let here = self.significant.get(self.pos).copied().unwrap_or(0);
        let before = self
            .significant
            .get(self.pos.saturating_sub(1))
            .copied()
            .unwrap_or(0);
        self.tokens[before..here]
            .iter()
            .any(|t| t.kind == T::LineBreak)
    }

    fn snippet_line(&mut self) {
        let docs = (0..)
            .step_by(2)
            .find(|i| self.nth(*i) != T::Doc)
            .unwrap_or(0);
        if matches!(self.nth(docs), T::At | T::Pub | T::Import) || self.declares(docs) {
            self.item();
        } else {
            self.statement();
        }
    }

    fn item(&mut self) {
        let mark = self.mark();
        let first = self.token(0).start;
        let docs = self.docs();
        let attributes = self.attributes();
        let public = self.eat(T::Pub);
        if self.at(T::Import) {
            if docs || attributes || public {
                self.said_before_import(first, docs);
            } else if !self.snippet {
                self.misplaced("after the first declaration: imports come first");
            }
            self.import();
        } else if self.declares(0) {
            self.declaration_at(mark);
        } else if attributes || public || (docs && !self.at_end()) {
            self.expected("a declaration");
            self.skip_line();
            self.eat(T::Newline);
        } else if docs {
            self.say_loose_docs(first);
        } else {
            self.outside_function();
        }
    }

    fn said_before_import(&mut self, first: usize, docs: bool) {
        if docs {
            self.say_loose_docs(first);
        } else {
            self.misplaced("after `@` or `pub`");
        }
    }

    /// A line that only means something in a function or in a component.
    fn outside_function(&mut self) {
        let here = self.token(0);
        let part = self.at_part() || matches!(self.nth(0), T::On | T::Export);
        let what = match self.nth(0) {
            _ if part => "A handler or a field",
            T::Let | T::Var => "A value",
            T::Name | T::Capital
                if self.nth(1).assigns()
                    || matches!(self.nth(1), T::Dot | T::LParen | T::LBracket) =>
            {
                "A statement"
            }
            T::If
            | T::While
            | T::For
            | T::Match
            | T::Return
            | T::Fail
            | T::Stop
            | T::Skip
            | T::Pass
            | T::Emit
            | T::Check
            | T::Require
            | T::Wait => "A statement",
            _ => {
                self.expected("a declaration");
                self.skip_line();
                self.eat(T::Newline);
                return;
            }
        };
        let args = [("what", what.to_owned())];
        self.said
            .say(&OUTSIDE_FUNCTION, &args, here.start, here.end);
        self.any_line();
    }

    /// Whether the token `i` ahead begins a declaration.
    fn declares(&self, i: usize) -> bool {
        match self.nth(i) {
            T::Const | T::Shared | T::Func | T::Struct | T::Enum | T::Component => true,
            T::Name => match self.text_of(i) {
                "event" | "error" | "interface" => self.nth(i + 1) == T::Capital,
                "system" => self.nth(i + 1) == T::Name && self.nth(i + 2) == T::LParen,
                "test" | "bench" | "tool" => matches!(self.nth(i + 1), T::Text | T::TextOpen),
                _ => false,
            },
            _ => false,
        }
    }

    /// The `##` lines here, as children of the node that is open.
    pub(super) fn docs(&mut self) -> bool {
        let here = self.at(T::Doc);
        while self.at(T::Doc) {
            self.bump();
            self.eat(T::Newline);
        }
        here
    }

    /// The attributes here: `@name(arguments)`, each on its line or on the line of the next.
    pub(super) fn attributes(&mut self) -> bool {
        let here = self.at(T::At);
        while self.at(T::At) {
            self.start(N::Attribute);
            self.bump();
            self.name("an attribute");
            if self.at(T::LParen) {
                self.group(N::Args, false, Self::argument);
            }
            self.finish();
            if self.at(T::Newline) {
                self.bump();
            }
        }
        here
    }

    fn import(&mut self) {
        self.start(N::Import);
        self.bump();
        self.start(N::Path);
        loop {
            self.name("a module");
            if !self.eat(T::Dot) {
                break;
            }
        }
        self.finish();
        if self.at(T::LParen) {
            self.group(N::ImportNames, true, |p| {
                if matches!(p.nth(0), T::Name | T::Capital) {
                    p.bump();
                } else {
                    p.expected("a name of the module");
                }
            });
        }
        self.line_end();
        self.finish();
    }

    /// A declaration that begins here.
    pub(super) fn declaration(&mut self) {
        let mark = self.mark();
        if self.at(T::Import) {
            self.import();
        } else {
            self.declaration_at(mark);
        }
    }

    /// A declaration whose documentation and attributes begin at `mark`.
    fn declaration_at(&mut self, mark: super::Mark) {
        let kind = match (self.nth(0), self.text_of(0)) {
            (T::Const, _) => N::Const,
            (T::Shared, _) => N::Shared,
            (T::Func, _) => N::Func,
            (T::Struct, _) => N::Struct,
            (T::Enum, _) => N::Enum,
            (T::Component, _) => N::Component,
            (_, "error") => N::ErrorType,
            (_, "event") => N::Event,
            (_, "interface") => N::Interface,
            (_, "system") => N::System,
            (_, "test") => N::Test,
            (_, "bench") => N::Bench,
            _ => N::Tool,
        };
        self.start_at(mark, kind);
        self.bump();
        match kind {
            N::Const => {
                self.capital("a constant");
                self.typed_value();
            }
            N::Shared => {
                if self.expect(T::Var, "`var`") {
                    self.name("a shared value");
                    self.typed_value();
                } else {
                    self.line_end();
                }
            }
            N::Func => self.function(),
            N::Struct => {
                self.capital("a struct");
                self.generics();
                self.promises();
                self.block(Self::member, None);
            }
            N::Enum | N::ErrorType => {
                self.capital("a type");
                if kind == N::Enum {
                    self.generics();
                }
                self.block(Self::case_line, Some(Self::cases));
            }
            N::Component => {
                self.capital("a component");
                self.block(Self::part, None);
            }
            N::Event => {
                self.capital("an event");
                self.parameters();
                self.line_end();
            }
            N::Interface => {
                self.capital("an interface");
                self.block(Self::signature_line, Some(Self::signature));
            }
            N::System => self.system(),
            _ => self.titled(kind),
        }
        self.finish();
    }

    /// `: type = value` and the end of the line, the type being optional.
    fn typed_value(&mut self) {
        if self.eat(T::Colon) {
            self.a_type();
        }
        if self.expect(T::Assign, "`=`") {
            self.expression();
        }
        self.line_end();
    }

    /// The part of a function after `func`.
    pub(super) fn function(&mut self) {
        self.name("a function");
        self.generics();
        if self.at(T::LParen) {
            self.parameters();
        } else {
            self.expected("`(`");
        }
        self.result();
        self.body();
    }

    fn result(&mut self) {
        if self.eat(T::Arrow) {
            self.a_type();
        }
    }

    fn generics(&mut self) {
        if self.at(T::LBracket) {
            self.group(N::Generics, true, |p| {
                p.start(N::Generic);
                p.capital("a type");
                if p.eat(T::Colon) {
                    p.a_type();
                }
                p.finish();
            });
        }
    }

    /// Parameters between brackets, when they are there.
    pub(super) fn parameters(&mut self) {
        if self.at(T::LParen) {
            self.group(N::Params, false, |p| {
                p.start(N::Param);
                p.attributes();
                p.name("a parameter");
                if p.expect(T::Colon, "`:` and a type") {
                    p.type_of_parameter();
                }
                if p.eat(T::Assign) {
                    p.expression();
                }
                p.finish();
            });
        }
    }

    fn promises(&mut self) {
        if !self.at(T::Is) {
            return;
        }
        self.start(N::Promises);
        self.bump();
        loop {
            self.capital("an interface");
            if !self.eat(T::Comma) {
                break;
            }
        }
        self.finish();
    }

    /// `case, case` on one line.
    fn cases(&mut self) {
        loop {
            self.case();
            if !self.eat(T::Comma) {
                break;
            }
        }
    }

    /// The cases stand one on each line.
    fn case_line(&mut self) {
        let mark = self.mark();
        let first = self.token(0).start;
        let docs = self.docs();
        if docs && self.at_end() {
            self.say_loose_docs(first);
            return;
        }
        self.start_at(mark, N::Case);
        self.capital("a case");
        self.parameters();
        self.finish();
        self.line_end();
    }

    fn case(&mut self) {
        self.start(N::Case);
        self.capital("a case");
        self.parameters();
        self.finish();
    }

    fn signature(&mut self) {
        self.start(N::Signature);
        self.eat(T::Var);
        if self.expect(T::Func, "`func`") {
            self.name("a function");
            if self.at(T::LParen) {
                self.parameters();
            } else {
                self.expected("`(`");
            }
            self.result();
        }
        self.finish();
    }

    fn signature_line(&mut self) {
        if self.at(T::Doc) {
            self.statement(); // says that it describes nothing
            return;
        }
        self.signature();
        self.line_end();
    }

    fn system(&mut self) {
        self.name("a system");
        self.group(N::Views, true, |p| {
            p.start(N::View);
            if (p.at_name("with") || p.at_name("without")) && p.nth(1) == T::Capital {
                p.bump();
                p.bump();
            } else {
                p.eat(T::Var);
                p.name("a component");
                if p.expect(T::Colon, "`:`") {
                    p.capital("a component");
                }
            }
            p.finish();
        });
        self.every();
        self.body();
    }

    /// `every` and a time, when they are there.
    pub(super) fn every(&mut self) {
        if self.at_name("every") {
            self.bump();
            self.expression();
        }
    }

    /// `test`, `bench` or `tool`: a title, parameters where they are allowed, and the body.
    fn titled(&mut self, kind: N) {
        if !self.eat(T::Text) {
            self.expected("a title without values");
        }
        if kind != N::Bench {
            if kind == N::Tool && !self.at(T::LParen) {
                self.expected("`(`");
            }
            self.parameters();
        }
        if kind == N::Tool {
            self.result();
        }
        self.body();
    }
}
