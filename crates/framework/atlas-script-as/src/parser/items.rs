//! Declarations (grammar section 3).

use super::Parser;
use crate::syntax::NodeKind as N;
use crate::token::TokenKind as T;

/// Where declarations are being read.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Context {
    Script,
    Namespace,
    Class,
    Interface,
}

/// Words that may come before a declaration.
// fixed: grammar section 3 (`shared`, `external`, `abstract`, `final`; `private`, `protected` are reserved)
const MODIFIERS: [&str; 4] = ["shared", "external", "abstract", "final"];

/// Words that may follow the parameters of a function.
// fixed: grammar `FUNCATTR`
const FUNCTION_ATTRIBUTES: [&str; 4] = ["override", "final", "explicit", "property"];

/// What the tokens ahead declare.
enum Shape {
    Func,
    Constructor,
    InterfaceMethod,
    VirtProp,
    Var,
    Unknown,
}

impl Parser<'_> {
    /// Declarations up to a `}` (left for the caller) or the end of the input.
    pub(super) fn items(&mut self, context: Context) {
        loop {
            if self.at_eof() || (context != Context::Script && self.at(T::RBrace)) {
                return;
            }
            let before = self.pos;
            self.item(context);
            if self.pos == before {
                self.skip_unexpected("a declaration");
            }
        }
    }

    fn at_modifier(&self) -> bool {
        self.at(T::Private) || self.at(T::Protected) || MODIFIERS.iter().any(|m| self.at_word(m))
    }

    fn item(&mut self, context: Context) {
        let file_level = matches!(context, Context::Script | Context::Namespace);
        if file_level && self.eat(T::Semi) {
            return;
        }
        let checkpoint = self.checkpoint();
        self.metadata();
        let mut external = false;
        while self.at_modifier() {
            external |= self.at_word("external");
            self.bump();
        }
        let kind = match self.nth(0) {
            T::Namespace if file_level => N::Namespace,
            T::Enum => N::Enum,
            T::Typedef => N::Typedef,
            T::Funcdef => N::Funcdef,
            T::Class => N::Class,
            T::Mixin => N::Mixin,
            T::Interface => N::Interface,
            T::Import => N::Import,
            _ => match self.shape(context, external) {
                Shape::Func | Shape::Constructor => N::Func,
                Shape::InterfaceMethod => N::InterfaceMethod,
                Shape::VirtProp => N::VirtProp,
                Shape::Var => N::Var,
                Shape::Unknown => {
                    self.skip_unexpected("a declaration");
                    return;
                }
            },
        };
        self.start_at(checkpoint, kind);
        match kind {
            N::Namespace => self.namespace(),
            N::Enum => self.enum_body(),
            N::Typedef => self.typedef(),
            N::Funcdef => self.funcdef(),
            N::Class => self.class_body(),
            N::Mixin => {
                self.bump();
                self.start(N::Class);
                if self.at(T::Class) {
                    self.class_body();
                } else {
                    self.expected("`class`");
                }
                self.finish();
            }
            N::Interface => self.interface_body(),
            N::Import => self.import(),
            N::Func => self.func(),
            N::InterfaceMethod => self.interface_method(),
            N::VirtProp => self.virtprop(),
            _ => self.var_rest(),
        }
        self.finish();
    }

    /// Looks ahead (without building anything) to tell a function from a variable or a
    /// virtual property.
    fn shape(&self, context: Context, external: bool) -> Shape {
        let i = self.pos;
        let constructor = self.at(T::Tilde) || (self.at(T::Ident) && self.nth(1) == T::LParen);
        if context == Context::Class && constructor {
            return Shape::Constructor;
        }
        let Some(mut k) = self.scan_type(i, 0) else {
            return Shape::Unknown;
        };
        if self.kind_at(k) == T::Amp {
            k += 1;
        }
        if self.kind_at(k) != T::Ident {
            return Shape::Var;
        }
        match self.kind_at(k + 1) {
            T::LParen if context == Context::Interface => Shape::InterfaceMethod,
            T::LParen => {
                let Some(after) = self.after_parens(k + 1) else {
                    return Shape::Func;
                };
                let attribute = self.kind_at(after) == T::Ident
                    && FUNCTION_ATTRIBUTES.contains(&self.text_at(after));
                match self.kind_at(after) {
                    T::LBrace | T::Const => Shape::Func,
                    T::Semi if external => Shape::Func,
                    _ if attribute => Shape::Func,
                    _ => Shape::Var,
                }
            }
            T::LBrace => Shape::VirtProp,
            _ => Shape::Var,
        }
    }

    fn namespace(&mut self) {
        self.bump();
        self.expect(T::Ident, "a name");
        while self.eat(T::ColonColon) {
            self.expect(T::Ident, "a name");
        }
        let open = self.pos;
        if self.expect(T::LBrace, "`{`") {
            self.items(Context::Namespace);
            self.expect_close(T::RBrace, "`}`", open);
        }
    }

    fn enum_body(&mut self) {
        self.bump();
        self.expect(T::Ident, "a name");
        if self.eat(T::Semi) {
            return;
        }
        let open = self.pos;
        if !self.expect(T::LBrace, "`{` or `;`") {
            return;
        }
        while self.at(T::Ident) {
            self.start(N::EnumValue);
            self.bump();
            if self.eat(T::Eq) {
                self.binary(0);
            }
            self.finish();
            if !self.eat(T::Comma) {
                break;
            }
        }
        self.expect_close(T::RBrace, "`}`", open);
    }

    fn typedef(&mut self) {
        self.bump();
        if self.nth(0).is_primitive() {
            self.bump();
        } else {
            self.expected("a primitive type");
        }
        self.expect(T::Ident, "a name");
        self.expect(T::Semi, "`;`");
    }

    fn funcdef(&mut self) {
        self.bump();
        self.type_();
        self.eat(T::Amp);
        self.expect(T::Ident, "a name");
        self.param_list();
        self.expect(T::Semi, "`;`");
    }

    fn import(&mut self) {
        self.bump();
        self.type_();
        self.eat(T::Amp);
        self.expect(T::Ident, "a name");
        self.param_list();
        self.function_attributes();
        if self.at_word("from") {
            self.bump();
        } else {
            self.expected("`from`");
        }
        self.expect(T::String, "a module name in quotes");
        self.expect(T::Semi, "`;`");
    }

    /// `class` and the rest of a class (its modifiers are already in the node).
    fn class_body(&mut self) {
        self.bump();
        self.expect(T::Ident, "a name");
        self.type_body(Context::Class);
    }

    fn interface_body(&mut self) {
        self.bump();
        self.expect(T::Ident, "a name");
        self.type_body(Context::Interface);
    }

    /// `;`, or the base list and the braced members of a class or interface.
    fn type_body(&mut self, context: Context) {
        if self.eat(T::Semi) {
            return;
        }
        if self.at(T::Colon) {
            self.start(N::BaseList);
            self.bump();
            self.expect(T::Ident, "a base name");
            while self.eat(T::Comma) {
                self.expect(T::Ident, "a base name");
            }
            self.finish();
        }
        let open = self.pos;
        if self.expect(T::LBrace, "`{`") {
            self.items(context);
            self.expect_close(T::RBrace, "`}`", open);
        }
    }

    fn function_attributes(&mut self) {
        while FUNCTION_ATTRIBUTES.iter().any(|w| self.at_word(w)) {
            self.bump();
        }
    }

    /// A function, constructor or destructor (modifiers already in the node).
    fn func(&mut self) {
        if self.eat(T::Tilde) {
            self.expect(T::Ident, "a name");
        } else if self.at(T::Ident) && self.nth(1) == T::LParen {
            self.bump();
        } else {
            self.type_();
            self.eat(T::Amp);
            self.expect(T::Ident, "a name");
        }
        self.param_list();
        self.eat(T::Const);
        self.function_attributes();
        if !self.eat(T::Semi) {
            self.block();
        }
    }

    fn interface_method(&mut self) {
        self.type_();
        self.eat(T::Amp);
        self.expect(T::Ident, "a name");
        self.param_list();
        self.eat(T::Const);
        self.expect(T::Semi, "`;`");
    }

    fn virtprop(&mut self) {
        self.type_();
        self.eat(T::Amp);
        self.expect(T::Ident, "a name");
        let open = self.pos;
        if !self.expect(T::LBrace, "`{`") {
            return;
        }
        loop {
            if self.at_word("get") || self.at_word("set") {
                self.start(N::Accessor);
                self.bump();
                self.eat(T::Const);
                self.function_attributes();
                if !self.eat(T::Semi) {
                    self.block();
                }
                self.finish();
            } else if self.at(T::RBrace) || self.at_eof() {
                break;
            } else {
                self.skip_unexpected("an accessor (`get` or `set`)");
            }
        }
        self.expect_close(T::RBrace, "`}`", open);
    }

    /// The type and declarators of a variable declaration, up to its `;`.
    pub(super) fn var_rest(&mut self) {
        self.type_();
        loop {
            self.start(N::Declarator);
            self.expect(T::Ident, "a name");
            if self.eat(T::Eq) {
                if self.at(T::LBrace) {
                    self.init_list();
                } else {
                    self.assign();
                }
            } else if self.at(T::LParen) {
                self.arg_list();
            }
            self.finish();
            if !self.eat(T::Comma) {
                break;
            }
        }
        self.expect(T::Semi, "`;`");
    }

    /// Metadata blocks before a declaration: `[export, range(0, 20)]`, each attribute a name
    /// with an optional argument list (inspector-scripts section 4.1). The analyser checks the
    /// names and the arguments.
    pub(super) fn metadata(&mut self) {
        while self.at(T::LBracket) {
            self.start(N::Metadata);
            let open = self.pos;
            self.bump();
            loop {
                if !self.at(T::Ident) {
                    self.expected("an attribute name");
                    break;
                }
                self.start(N::Attribute);
                self.bump();
                if self.at(T::LParen) {
                    self.arg_list();
                }
                self.finish();
                if !self.eat(T::Comma) {
                    break;
                }
            }
            self.expect_close(T::RBracket, "`]`", open);
            self.finish();
        }
    }

    /// A variable declaration (statements and `for` headers), with its metadata blocks (the
    /// analyser refuses them on a local).
    pub(super) fn var(&mut self) {
        self.start(N::Var);
        self.metadata();
        self.var_rest();
        self.finish();
    }

    pub(super) fn param_list(&mut self) {
        self.start(N::ParamList);
        let open = self.pos;
        if !self.expect(T::LParen, "`(`") {
            self.finish();
            return;
        }
        if self.at(T::Void) && self.nth(1) == T::RParen {
            self.bump();
        }
        while self.can_start_type() || self.at(T::Ellipsis) {
            self.start(N::Param);
            if !self.eat(T::Ellipsis) {
                self.type_();
                self.type_modifier();
                self.eat(T::Ident);
                if self.eat(T::Eq) {
                    self.assign();
                } else {
                    self.eat(T::Ellipsis);
                }
            }
            self.finish();
            if !self.eat(T::Comma) {
                break;
            }
        }
        self.expect_close(T::RParen, "`)`", open);
        self.finish();
    }

    /// `&` with `in`, `out` or `inout` and `if_handle_then_const`.
    pub(super) fn type_modifier(&mut self) {
        if self.eat(T::Amp) {
            if self.at(T::In) || self.at(T::Out) || self.at(T::Inout) {
                self.bump();
            }
            if self.at_word("if_handle_then_const") {
                self.bump();
            }
        }
    }
}
