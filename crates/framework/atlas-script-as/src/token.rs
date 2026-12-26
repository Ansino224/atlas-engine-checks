//! Token kinds and the reserved-word and punctuation tables (grammar section 2).

/// What a token is. Trivia (whitespace, comments, characters that are not part of the language)
/// is kept in the tree so it stays lossless; the parser skips it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[expect(missing_docs, reason = "each variant is the token it names")]
pub enum TokenKind {
    // Trivia.
    Whitespace,
    LineComment,
    BlockComment,
    /// A character that is not part of the language (reported by the lexer).
    Unknown,
    /// The end of the input: what the parser sees after the last token (never in a tree).
    Eof,
    // Classes.
    Ident,
    Number,
    String,
    // Reserved words.
    And,
    Auto,
    Bool,
    Break,
    Case,
    Cast,
    Catch,
    Class,
    Const,
    Continue,
    Default,
    Do,
    Double,
    Else,
    Enum,
    False,
    Float,
    For,
    Funcdef,
    If,
    Import,
    In,
    Inout,
    Int,
    Interface,
    Int8,
    Int16,
    Int32,
    Int64,
    Is,
    Mixin,
    Namespace,
    Not,
    Null,
    Or,
    Out,
    Private,
    Protected,
    Return,
    Switch,
    True,
    Try,
    Typedef,
    Uint,
    Uint8,
    Uint16,
    Uint32,
    Uint64,
    Void,
    While,
    Xor,
    // Punctuation.
    LParen,
    RParen,
    LBracket,
    RBracket,
    LBrace,
    RBrace,
    Comma,
    Semi,
    Colon,
    ColonColon,
    Dot,
    Ellipsis,
    Question,
    At,
    Tilde,
    Bang,
    NotIs,
    Plus,
    PlusPlus,
    PlusEq,
    Minus,
    MinusMinus,
    MinusEq,
    Star,
    StarEq,
    StarStar,
    StarStarEq,
    Slash,
    SlashEq,
    Percent,
    PercentEq,
    Amp,
    AmpAmp,
    AmpEq,
    Pipe,
    PipePipe,
    PipeEq,
    Caret,
    CaretCaret,
    CaretEq,
    Lt,
    LtEq,
    LtLt,
    LtLtEq,
    /// `>` alone: longer operators that start with `>` are built by the parser.
    Gt,
    Eq,
    EqEq,
    BangEq,
}

/// Reserved words and their kinds.
// fixed: the reserved words of grammar section 2
pub(crate) const KEYWORDS: &[(&str, TokenKind)] = &[
    ("and", TokenKind::And),
    ("auto", TokenKind::Auto),
    ("bool", TokenKind::Bool),
    ("break", TokenKind::Break),
    ("case", TokenKind::Case),
    ("cast", TokenKind::Cast),
    ("catch", TokenKind::Catch),
    ("class", TokenKind::Class),
    ("const", TokenKind::Const),
    ("continue", TokenKind::Continue),
    ("default", TokenKind::Default),
    ("do", TokenKind::Do),
    ("double", TokenKind::Double),
    ("else", TokenKind::Else),
    ("enum", TokenKind::Enum),
    ("false", TokenKind::False),
    ("float", TokenKind::Float),
    ("for", TokenKind::For),
    ("funcdef", TokenKind::Funcdef),
    ("if", TokenKind::If),
    ("import", TokenKind::Import),
    ("in", TokenKind::In),
    ("inout", TokenKind::Inout),
    ("int", TokenKind::Int),
    ("interface", TokenKind::Interface),
    ("int8", TokenKind::Int8),
    ("int16", TokenKind::Int16),
    ("int32", TokenKind::Int32),
    ("int64", TokenKind::Int64),
    ("is", TokenKind::Is),
    ("mixin", TokenKind::Mixin),
    ("namespace", TokenKind::Namespace),
    ("not", TokenKind::Not),
    ("null", TokenKind::Null),
    ("or", TokenKind::Or),
    ("out", TokenKind::Out),
    ("private", TokenKind::Private),
    ("protected", TokenKind::Protected),
    ("return", TokenKind::Return),
    ("switch", TokenKind::Switch),
    ("true", TokenKind::True),
    ("try", TokenKind::Try),
    ("typedef", TokenKind::Typedef),
    ("uint", TokenKind::Uint),
    ("uint8", TokenKind::Uint8),
    ("uint16", TokenKind::Uint16),
    ("uint32", TokenKind::Uint32),
    ("uint64", TokenKind::Uint64),
    ("void", TokenKind::Void),
    ("while", TokenKind::While),
    ("xor", TokenKind::Xor),
];

/// Punctuation, longest first so the lexer takes the longest match.
// fixed: the punctuation of grammar section 2
pub(crate) const PUNCTUATION: &[(&str, TokenKind)] = &[
    ("**=", TokenKind::StarStarEq),
    ("<<=", TokenKind::LtLtEq),
    ("...", TokenKind::Ellipsis),
    ("::", TokenKind::ColonColon),
    ("++", TokenKind::PlusPlus),
    ("+=", TokenKind::PlusEq),
    ("--", TokenKind::MinusMinus),
    ("-=", TokenKind::MinusEq),
    ("**", TokenKind::StarStar),
    ("*=", TokenKind::StarEq),
    ("/=", TokenKind::SlashEq),
    ("%=", TokenKind::PercentEq),
    ("&&", TokenKind::AmpAmp),
    ("&=", TokenKind::AmpEq),
    ("||", TokenKind::PipePipe),
    ("|=", TokenKind::PipeEq),
    ("^^", TokenKind::CaretCaret),
    ("^=", TokenKind::CaretEq),
    ("<<", TokenKind::LtLt),
    ("<=", TokenKind::LtEq),
    ("==", TokenKind::EqEq),
    ("!=", TokenKind::BangEq),
    ("(", TokenKind::LParen),
    (")", TokenKind::RParen),
    ("[", TokenKind::LBracket),
    ("]", TokenKind::RBracket),
    ("{", TokenKind::LBrace),
    ("}", TokenKind::RBrace),
    (",", TokenKind::Comma),
    (";", TokenKind::Semi),
    (":", TokenKind::Colon),
    (".", TokenKind::Dot),
    ("?", TokenKind::Question),
    ("@", TokenKind::At),
    ("~", TokenKind::Tilde),
    ("!", TokenKind::Bang),
    ("+", TokenKind::Plus),
    ("-", TokenKind::Minus),
    ("*", TokenKind::Star),
    ("/", TokenKind::Slash),
    ("%", TokenKind::Percent),
    ("&", TokenKind::Amp),
    ("|", TokenKind::Pipe),
    ("^", TokenKind::Caret),
    ("<", TokenKind::Lt),
    (">", TokenKind::Gt),
    ("=", TokenKind::Eq),
];

/// The kind of a reserved word, or `None` for an identifier.
pub(crate) fn keyword(text: &str) -> Option<TokenKind> {
    KEYWORDS
        .iter()
        .find(|(k, _)| *k == text)
        .map(|(_, kind)| *kind)
}

impl TokenKind {
    /// Whitespace, a comment, or a character that is not part of the language.
    #[must_use]
    pub fn is_trivia(self) -> bool {
        matches!(
            self,
            Self::Whitespace | Self::LineComment | Self::BlockComment | Self::Unknown
        )
    }

    /// A primitive type word (grammar `PRIMTYPE`).
    #[must_use]
    pub fn is_primitive(self) -> bool {
        matches!(
            self,
            Self::Void
                | Self::Int
                | Self::Int8
                | Self::Int16
                | Self::Int32
                | Self::Int64
                | Self::Uint
                | Self::Uint8
                | Self::Uint16
                | Self::Uint32
                | Self::Uint64
                | Self::Float
                | Self::Double
                | Self::Bool
        )
    }

    /// A reserved word.
    #[must_use]
    pub fn is_keyword(self) -> bool {
        KEYWORDS.iter().any(|(_, kind)| *kind == self)
    }
}

/// One token: its kind and its byte range in the source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Token {
    /// What it is.
    pub kind: TokenKind,
    /// First byte.
    pub start: usize,
    /// One past the last byte.
    pub end: usize,
}
