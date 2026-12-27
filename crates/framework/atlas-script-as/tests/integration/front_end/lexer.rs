use atlas_script_as::{lex, TokenKind as T};

/// (kind, text, start) of every token, trivia included.
fn tokens(text: &str) -> Vec<(T, &str, usize)> {
    let lexed = lex("t.as", text);
    lexed
        .tokens
        .iter()
        .map(|t| (t.kind, &text[t.start..t.end], t.start))
        .collect()
}

fn significant(text: &str) -> Vec<(T, &str)> {
    tokens(text)
        .into_iter()
        .filter(|(k, _, _)| !k.is_trivia())
        .map(|(k, s, _)| (k, s))
        .collect()
}

#[test]
#[expect(clippy::too_many_lines, reason = "one table of every token form")]
fn lexer_tokens_every_l0_form_with_positions() {
    let text = "int x = 0x1F; // note\n/* block */ x >>= 2;";
    assert_eq!(
        tokens(text),
        vec![
            (T::Int, "int", 0),
            (T::Whitespace, " ", 3),
            (T::Ident, "x", 4),
            (T::Whitespace, " ", 5),
            (T::Eq, "=", 6),
            (T::Whitespace, " ", 7),
            (T::Number, "0x1F", 8),
            (T::Semi, ";", 12),
            (T::Whitespace, " ", 13),
            (T::LineComment, "// note", 14),
            (T::Whitespace, "\n", 21),
            (T::BlockComment, "/* block */", 22),
            (T::Whitespace, " ", 33),
            (T::Ident, "x", 34),
            (T::Whitespace, " ", 35),
            (T::Gt, ">", 36),
            (T::Gt, ">", 37),
            (T::Eq, "=", 38),
            (T::Whitespace, " ", 39),
            (T::Number, "2", 40),
            (T::Semi, ";", 41),
        ]
    );

    // Every number form is one token.
    for number in [
        "123", "0xff", "0XFF", "0b101", "0B1", "0o17", "0O7", "0d99", "0D9", "1.5", ".5", "1.",
        "1e10", "2.5E-3", "3e+2", "1.5f", "1e3F", "2.f",
    ] {
        assert_eq!(significant(number), vec![(T::Number, number)], "{number}");
        assert!(lex("t.as", number).diagnostics.is_empty(), "{number}");
    }
    // The three string forms.
    for string in [
        r#""plain""#,
        r#""esc \" \\ \n""#,
        "'single'",
        r"'it\'s'",
        "\"\"\"heredoc\nacross \"lines\"\n\"\"\"",
    ] {
        assert_eq!(significant(string), vec![(T::String, string)], "{string}");
    }
    // Every punctuation token, longest match first; `>` is never joined.
    let punctuation = "( ) [ ] { } , ; : :: . ... ? @ ~ ! + ++ += - -- -= * *= ** **= / /= % %= \
                       & && &= | || |= ^ ^^ ^= < <= << <<= > = == !=";
    let kinds: Vec<T> = significant(punctuation).iter().map(|(k, _)| *k).collect();
    assert_eq!(
        kinds,
        vec![
            T::LParen,
            T::RParen,
            T::LBracket,
            T::RBracket,
            T::LBrace,
            T::RBrace,
            T::Comma,
            T::Semi,
            T::Colon,
            T::ColonColon,
            T::Dot,
            T::Ellipsis,
            T::Question,
            T::At,
            T::Tilde,
            T::Bang,
            T::Plus,
            T::PlusPlus,
            T::PlusEq,
            T::Minus,
            T::MinusMinus,
            T::MinusEq,
            T::Star,
            T::StarEq,
            T::StarStar,
            T::StarStarEq,
            T::Slash,
            T::SlashEq,
            T::Percent,
            T::PercentEq,
            T::Amp,
            T::AmpAmp,
            T::AmpEq,
            T::Pipe,
            T::PipePipe,
            T::PipeEq,
            T::Caret,
            T::CaretCaret,
            T::CaretEq,
            T::Lt,
            T::LtEq,
            T::LtLt,
            T::LtLtEq,
            T::Gt,
            T::Eq,
            T::EqEq,
            T::BangEq,
        ]
    );
    assert_eq!(
        significant(">>>= >="),
        vec![
            (T::Gt, ">"),
            (T::Gt, ">"),
            (T::Gt, ">"),
            (T::Eq, "="),
            (T::Gt, ">"),
            (T::Eq, "="),
        ]
    );
    // `!is` is one token only before the word `is`; reserved and contextual words.
    assert_eq!(
        significant("a !is b"),
        vec![(T::Ident, "a"), (T::NotIs, "!is"), (T::Ident, "b")]
    );
    assert_eq!(
        significant("!isReady"),
        vec![(T::Bang, "!"), (T::Ident, "isReady")]
    );
    assert_eq!(
        significant("class get uint64 not"),
        vec![
            (T::Class, "class"),
            (T::Ident, "get"),
            (T::Uint64, "uint64"),
            (T::Not, "not")
        ]
    );
    assert!(T::Uint64.is_primitive() && T::Class.is_keyword() && !T::Ident.is_keyword());
}

#[test]
fn lexer_recovers_after_a_bad_character() {
    let text = "int a = 1 $ 2;\nstring s = \"open;\nint b = 0x;\nint c = 3; /* never closed";
    let lexed = lex("bad.as", text);
    let found: Vec<(String, usize, usize)> = lexed
        .diagnostics
        .iter()
        .map(|d| {
            let span = d.span.as_ref().unwrap();
            assert_eq!(span.file, "bad.as");
            (d.code.to_string(), span.start, span.end)
        })
        .collect();
    let dollar = text.find('$').unwrap();
    let quote = text.find('"').unwrap();
    let hex = text.find("0x;").unwrap();
    let comment = text.find("/*").unwrap();
    assert_eq!(
        found,
        vec![
            ("ATL-LANG-0001".to_owned(), dollar, dollar + 1),
            ("ATL-LANG-0002".to_owned(), quote, quote + "\"open;".len()),
            ("ATL-LANG-0004".to_owned(), hex, hex + 2),
            ("ATL-LANG-0003".to_owned(), comment, text.len()),
        ]
    );
    // The lexer continues after each error: the later declarations are still tokens.
    let words: Vec<&str> = significant(text)
        .into_iter()
        .filter(|(k, _)| *k == T::Ident)
        .map(|(_, s)| s)
        .collect();
    assert_eq!(words, vec!["a", "string", "s", "b", "c"]);
    // Lossless even with errors.
    let joined: String = lexed.tokens.iter().map(|t| &text[t.start..t.end]).collect();
    assert_eq!(joined, text);
}
