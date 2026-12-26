//! The tokens of a file and the tables of words and signs (grammar section 2).

/// What a token is. The reserved words and the signs are named after their text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[expect(missing_docs, reason = "each word and sign is the text it names")]
pub enum TokenKind {
    // Trivia: never seen by the grammar.
    /// Spaces between tokens and at the start of a line.
    Space,
    /// A line break that ends no line of code: after an empty line or inside brackets.
    LineBreak,
    /// `#` to the end of the line.
    Comment,
    /// A piece that is no token; the lexer has reported it.
    Bad,

    // Layout.
    /// The end of a line of code (empty at the end of a file without a last line break).
    Newline,
    /// A block begins (always empty).
    Indent,
    /// A block ends (always empty).
    Dedent,
    /// The end of the text; only seen when looking ahead, never in the tree.
    Eof,

    /// `#! atlas script 1`, on the first line.
    Header,
    /// `## text`.
    Doc,
    /// A name that does not begin with a capital.
    Name,
    /// A name that begins with a capital.
    Capital,
    Int,
    Float,
    Duration,
    Angle,
    /// A text without values.
    Text,
    /// The start of a text with values, up to its first `{`.
    TextOpen,
    /// The part of a text between two values, from `}` to `{`.
    TextMid,
    /// The end of a text with values, from its last `}`.
    TextClose,
    /// How a value in a text is written: `:.2`.
    Format,

    // Reserved words.
    And,
    Check,
    Component,
    Const,
    Elif,
    Else,
    Emit,
    Enum,
    Export,
    False,
    Fail,
    For,
    Func,
    If,
    Import,
    In,
    Is,
    Let,
    Match,
    None,
    Not,
    On,
    Or,
    Pass,
    Pub,
    Require,
    Return,
    Shared,
    Skip,
    Stop,
    Struct,
    Then,
    True,
    Try,
    Var,
    Wait,
    While,

    // Signs.
    LParen,
    RParen,
    LBracket,
    RBracket,
    LBrace,
    RBrace,
    Comma,
    Colon,
    Dot,
    At,
    Arrow,
    Assign,
    PlusAssign,
    MinusAssign,
    StarAssign,
    SlashAssign,
    FloorAssign,
    PercentAssign,
    Plus,
    Minus,
    Star,
    Slash,
    Floor,
    Percent,
    Equal,
    NotEqual,
    Less,
    LessEqual,
    Greater,
    GreaterEqual,
}

use TokenKind as T;

/// Every reserved word, in alphabetical order. The words that mean something only in their place
/// (`event`, `every`, `until` and the others of grammar section 2) are names here.
pub(crate) const RESERVED: [(&str, TokenKind); 37] = [
    ("and", T::And),
    ("check", T::Check),
    ("component", T::Component),
    ("const", T::Const),
    ("elif", T::Elif),
    ("else", T::Else),
    ("emit", T::Emit),
    ("enum", T::Enum),
    ("export", T::Export),
    ("fail", T::Fail),
    ("false", T::False),
    ("for", T::For),
    ("func", T::Func),
    ("if", T::If),
    ("import", T::Import),
    ("in", T::In),
    ("is", T::Is),
    ("let", T::Let),
    ("match", T::Match),
    ("none", T::None),
    ("not", T::Not),
    ("on", T::On),
    ("or", T::Or),
    ("pass", T::Pass),
    ("pub", T::Pub),
    ("require", T::Require),
    ("return", T::Return),
    ("shared", T::Shared),
    ("skip", T::Skip),
    ("stop", T::Stop),
    ("struct", T::Struct),
    ("then", T::Then),
    ("true", T::True),
    ("try", T::Try),
    ("var", T::Var),
    ("wait", T::Wait),
    ("while", T::While),
]; // fixed: grammar section 2

/// The signs, a longer one before the shorter ones it begins with.
pub(crate) const SIGNS: [(&str, TokenKind); 30] = [
    ("//=", T::FloorAssign),
    ("->", T::Arrow),
    ("+=", T::PlusAssign),
    ("-=", T::MinusAssign),
    ("*=", T::StarAssign),
    ("/=", T::SlashAssign),
    ("%=", T::PercentAssign),
    ("//", T::Floor),
    ("==", T::Equal),
    ("!=", T::NotEqual),
    ("<=", T::LessEqual),
    (">=", T::GreaterEqual),
    ("(", T::LParen),
    (")", T::RParen),
    ("[", T::LBracket),
    ("]", T::RBracket),
    ("{", T::LBrace),
    ("}", T::RBrace),
    (",", T::Comma),
    (":", T::Colon),
    (".", T::Dot),
    ("@", T::At),
    ("=", T::Assign),
    ("+", T::Plus),
    ("-", T::Minus),
    ("*", T::Star),
    ("/", T::Slash),
    ("%", T::Percent),
    ("<", T::Less),
    (">", T::Greater),
]; // fixed: grammar sections 3 to 6

/// The kind of a reserved word.
pub(crate) fn reserved(word: &str) -> Option<TokenKind> {
    RESERVED
        .binary_search_by_key(&word, |(text, _)| text)
        .ok()
        .map(|i| RESERVED[i].1)
}

impl TokenKind {
    /// Spaces, line breaks that end nothing, comments and pieces that are no token.
    #[must_use]
    pub fn is_trivia(self) -> bool {
        matches!(self, T::Space | T::LineBreak | T::Comment | T::Bad)
    }

    /// The end of a line, or the start or end of a block.
    #[must_use]
    pub fn is_layout(self) -> bool {
        matches!(self, T::Newline | T::Indent | T::Dedent)
    }

    /// A name or a reserved word: what may stand after a dot and before the colon of an argument.
    #[must_use]
    pub fn is_word(self) -> bool {
        matches!(self, T::Name | T::Capital) || RESERVED.iter().any(|(_, kind)| *kind == self)
    }

    pub(crate) fn opens(self) -> bool {
        matches!(self, T::LParen | T::LBracket | T::LBrace)
    }

    pub(crate) fn closes(self) -> bool {
        matches!(self, T::RParen | T::RBracket | T::RBrace)
    }

    /// The closing bracket of an opening one.
    pub(crate) fn closer(self) -> Self {
        match self {
            T::LParen => T::RParen,
            T::LBracket => T::RBracket,
            _ => T::RBrace,
        }
    }

    /// Stores a value: `=` and its family.
    pub(crate) fn assigns(self) -> bool {
        matches!(
            self,
            T::Assign
                | T::PlusAssign
                | T::MinusAssign
                | T::StarAssign
                | T::SlashAssign
                | T::FloorAssign
                | T::PercentAssign
        )
    }

    /// Compares two values, without the words `in` and `is`.
    pub(crate) fn compares(self) -> bool {
        matches!(
            self,
            T::Equal | T::NotEqual | T::Less | T::LessEqual | T::Greater | T::GreaterEqual
        )
    }
}

/// A token: a kind and a byte range of the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Token {
    /// What it is.
    pub kind: TokenKind,
    /// First byte.
    pub start: usize,
    /// One past the last byte.
    pub end: usize,
}
