//! Tests of `colour`: the mode rules, the SGR output, the stripper and the renderer's escapes.

use crate::{
    strip_sgr, Applicability, ColourMode, Diagnostic, Environment, ErrorCode, ErrorInfo, Fix, Kind,
    Location, Severity, Span,
};

const RESET: &str = "\u{1b}[0m";
const SOURCE: &str = "fn main() {\n    let x = 1;\n}\n";
/// Source text that contains an escape byte, as a file with terminal codes in a string may.
const SOURCE_WITH_ESCAPE: &str = "let s = \"\u{1b}[31mred\u{1b}[0m\";\n";

fn source_of(file: &str) -> Option<&'static str> {
    match file {
        "main.rs" => Some(SOURCE),
        "esc.rs" => Some(SOURCE_WITH_ESCAPE),
        _ => None,
    }
}

fn info(severity: Severity, message: &'static str, hint: &'static str) -> ErrorInfo {
    ErrorInfo {
        code: ErrorCode::new("TEST", 7),
        kind: Kind::Content,
        severity,
        message,
        hint,
    }
}

fn sample(severity: Severity) -> Diagnostic {
    Diagnostic::new(
        &info(severity, "unused `{name}`", "remove it"),
        &[("name", "x".to_owned())],
    )
    .at(Location::new("main.rs", 2, 9))
    .with_span(Span::new("main.rs", 20, 21))
    .with_label(Span::new("main.rs", 16, 17), "declared here")
    .with_note("shadowed later")
    .with_cause("parser state")
    .with_hint("first line\nsecond line")
    .with_fix(Fix::new("rename", Applicability::Safe).edit(Span::new("main.rs", 20, 21), "_x"))
}

fn env(stdout_is_terminal: bool) -> Environment {
    Environment {
        stdout_is_terminal,
        ..Environment::default()
    }
}

fn terminal_vars(vars: &'static [(&'static str, &'static str)]) -> Environment {
    Environment::from_lookup(true, |name| {
        vars.iter()
            .find(|(k, _)| *k == name)
            .map(|(_, v)| (*v).to_owned())
    })
}

#[test]
fn never_is_byte_identical_to_the_plain_renderer() {
    for severity in [
        Severity::Info,
        Severity::Warning,
        Severity::Error,
        Severity::Fatal,
    ] {
        let d = sample(severity);
        let plain = d.render(source_of);
        for environment in [env(false), env(true)] {
            assert_eq!(
                d.render_styled(source_of, ColourMode::Never, &environment),
                plain
            );
        }
    }
}

#[test]
fn always_adds_sgr_and_stripping_gives_the_plain_text() {
    let d = sample(Severity::Error);
    let plain = d.render(source_of);
    let coloured = d.render_styled(source_of, ColourMode::Always, &env(false));
    assert!(coloured.contains("\u{1b}["), "no SGR in {coloured:?}");
    assert_ne!(coloured, plain);
    assert_eq!(strip_sgr(&coloured), plain);
}

#[test]
fn auto_is_plain_when_not_a_terminal() {
    let d = sample(Severity::Error);
    let plain = d.render(source_of);
    assert_eq!(
        d.render_styled(source_of, ColourMode::Auto, &env(false)),
        plain
    );
}

#[test]
fn auto_is_plain_when_no_color_is_set_even_if_empty_is_not_set() {
    let d = sample(Severity::Error);
    let plain = d.render(source_of);
    let environment = terminal_vars(&[("NO_COLOR", "1")]);
    assert!(environment.no_color);
    assert_eq!(
        d.render_styled(source_of, ColourMode::Auto, &environment),
        plain
    );
}

#[test]
fn no_color_set_to_empty_string_does_not_disable_colour() {
    let d = sample(Severity::Error);
    let plain = d.render(source_of);
    let environment = terminal_vars(&[("NO_COLOR", "")]);
    assert!(!environment.no_color);
    let coloured = d.render_styled(source_of, ColourMode::Auto, &environment);
    assert_ne!(coloured, plain);
    assert_eq!(strip_sgr(&coloured), plain);
}

#[test]
fn clicolor_force_enables_colour_when_not_a_terminal() {
    let d = sample(Severity::Warning);
    let plain = d.render(source_of);
    let forced = Environment::from_lookup(false, |name| {
        (name == "CLICOLOR_FORCE").then(|| "1".to_owned())
    });
    assert_ne!(d.render_styled(source_of, ColourMode::Auto, &forced), plain);
    let zero = Environment::from_lookup(false, |name| {
        (name == "CLICOLOR_FORCE").then(|| "0".to_owned())
    });
    assert_eq!(d.render_styled(source_of, ColourMode::Auto, &zero), plain);
}

#[test]
fn term_dumb_disables_auto_colour() {
    let d = sample(Severity::Error);
    let plain = d.render(source_of);
    let dumb = terminal_vars(&[("TERM", "dumb")]);
    assert_eq!(d.render_styled(source_of, ColourMode::Auto, &dumb), plain);
    let forced_dumb = terminal_vars(&[("TERM", "dumb"), ("CLICOLOR_FORCE", "1")]);
    assert_ne!(
        d.render_styled(source_of, ColourMode::Auto, &forced_dumb),
        plain
    );
}

#[test]
fn severity_picks_the_colour() {
    let cases = [
        (Severity::Error, "\u{1b}[1;31m", "error"),
        (Severity::Fatal, "\u{1b}[1;31m", "fatal"),
        (Severity::Warning, "\u{1b}[33m", "warning"),
        (Severity::Info, "\u{1b}[34m", "info"),
    ];
    for (severity, sgr, name) in cases {
        let coloured = sample(severity).render_styled(source_of, ColourMode::Always, &env(false));
        let headline = format!("{sgr}{name}{RESET}[");
        assert!(
            coloured.starts_with(&headline),
            "{name}: {coloured:?} should start with {headline:?}"
        );
    }
}

#[test]
fn every_sgr_sequence_is_reset_before_the_line_ends() {
    for severity in [Severity::Info, Severity::Warning, Severity::Error] {
        let coloured = sample(severity).render_styled(source_of, ColourMode::Always, &env(false));
        for line in coloured.split('\n') {
            // Every sequence starts with ESC [; the resets are among them, so openings are the rest.
            let reset = line.matches(RESET).count();
            let opened = line.matches("\u{1b}[").count() - reset;
            assert_eq!(opened, reset, "unbalanced SGR in line {line:?}");
        }
    }
}

#[test]
fn stripper_removes_only_complete_sgr_sequences() {
    assert_eq!(strip_sgr("a\u{1b}[1;31mb\u{1b}[0mc"), "abc");
    assert_eq!(strip_sgr("a\u{1b}[mb"), "ab");
    assert_eq!(strip_sgr("\u{1b}[31"), "\u{1b}[31");
    assert_eq!(strip_sgr("\u{1b}[2J"), "\u{1b}[2J");
    assert_eq!(strip_sgr("[31mred"), "[31mred");
    assert_eq!(strip_sgr("\u{1b}"), "\u{1b}");
    assert_eq!(strip_sgr("\u{e9}\u{1b}[32m\u{2713}"), "\u{e9}\u{2713}");
}

/// Deterministic generator for the property and fuzz-lite tests (no dependency).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % (n as u64)).unwrap_or(0)
    }

    fn flag(&mut self) -> bool {
        self.next().is_multiple_of(2)
    }

    fn text(&mut self, alphabet: &[&str], max_len: usize) -> String {
        let len = self.below(max_len + 1);
        (0..len)
            .map(|_| alphabet[self.below(alphabet.len())])
            .collect()
    }
}

const TEXT_ALPHABET: &[&str] = &[
    "a", "\u{e9}", " ", "`", "\"", "{", "}", "\n", "\u{2713}", "x", "\t",
];
const ESCAPE_ALPHABET: &[&str] = &[
    "\u{1b}", "[", "m", "0", "1", ";", "3", "\n", "\r", "\t", "\u{e9}", "\"", "\\", " ", "x",
    "\u{7}",
];

fn random_span(rng: &mut Rng, file: &str, source: &str) -> Span {
    let boundaries: Vec<usize> = source
        .char_indices()
        .map(|(i, _)| i)
        .chain(std::iter::once(source.len()))
        .collect();
    let a = boundaries[rng.below(boundaries.len())];
    let b = boundaries[rng.below(boundaries.len())];
    Span::new(file, a.min(b), a.max(b))
}

fn random_diagnostic(rng: &mut Rng, alphabet: &[&str]) -> Diagnostic {
    let severity = [
        Severity::Info,
        Severity::Warning,
        Severity::Error,
        Severity::Fatal,
    ][rng.below(4)];
    let message = rng.text(alphabet, 12);
    let mut d = Diagnostic::new(&info(severity, "{text}", ""), &[("text", message)]);
    let file = if rng.flag() { "main.rs" } else { "missing.rs" };
    let source = if file == "main.rs" { SOURCE } else { "" };
    if rng.flag() {
        d = d.at(Location::new(file, 1, 1));
    }
    if rng.flag() {
        d = d.with_span(random_span(rng, file, source));
    }
    for _ in 0..rng.below(3) {
        let label_file = if rng.flag() { "main.rs" } else { "missing.rs" };
        let label_source = if label_file == "main.rs" { SOURCE } else { "" };
        let span = random_span(rng, label_file, label_source);
        d = d.with_label(span, rng.text(alphabet, 6));
    }
    for _ in 0..rng.below(3) {
        d = d.with_hint(rng.text(alphabet, 8));
        d = d.with_note(rng.text(alphabet, 8));
        d = d.with_cause(rng.text(alphabet, 8));
    }
    if rng.flag() {
        let span = random_span(rng, "main.rs", SOURCE);
        d = d.with_fix(Fix::new(&rng.text(alphabet, 6), Applicability::Maybe).edit(span, "_"));
    }
    d
}

#[test]
fn stripping_coloured_output_gives_the_plain_text_for_random_diagnostics() {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    for _ in 0..500 {
        let d = random_diagnostic(&mut rng, TEXT_ALPHABET);
        let plain = d.render(source_of);
        let environment = Environment {
            stdout_is_terminal: rng.flag(),
            no_color: rng.flag(),
            term_dumb: rng.flag(),
            clicolor_force: rng.flag(),
        };
        for mode in [ColourMode::Auto, ColourMode::Always, ColourMode::Never] {
            let styled = d.render_styled(source_of, mode, &environment);
            assert_eq!(strip_sgr(&styled), plain, "mode {mode:?} for {d:?}");
            if mode == ColourMode::Never {
                assert_eq!(styled, plain);
            }
        }
    }
}

#[test]
fn messages_with_escape_bytes_and_brackets_do_not_break_the_stripper_or_the_renderer() {
    // An ESC in a message or a source line is shown as the text `\u{1b}`, so the plain output
    // holds no escape byte and the stripper removes only the renderer's own sequences.
    let mut rng = Rng(0x2545_f491_4f6c_dd1d);
    for _ in 0..500 {
        let mut d = random_diagnostic(&mut rng, ESCAPE_ALPHABET);
        d = d.with_hint(rng.text(ESCAPE_ALPHABET, 10));
        let plain = d.render(|f| match f {
            "main.rs" => Some(SOURCE),
            "esc.rs" => Some(SOURCE_WITH_ESCAPE),
            _ => None,
        });
        assert!(!plain.contains('\u{1b}'), "raw escape in {plain:?}");
        let environment = env(true);
        let styled = d.render_styled(
            |f| match f {
                "main.rs" => Some(SOURCE),
                "esc.rs" => Some(SOURCE_WITH_ESCAPE),
                _ => None,
            },
            ColourMode::Always,
            &environment,
        );
        assert_eq!(strip_sgr(&styled), plain);
        let raw = rng.text(ESCAPE_ALPHABET, 40);
        let stripped = strip_sgr(&raw);
        if !raw.contains('\u{1b}') {
            assert_eq!(stripped, raw);
        }
    }
    let esc = d_with_message("\u{1b}[31mred\u{1b}[0m");
    let plain = esc.render(source_of);
    assert!(plain.contains("\\u{1b}[31mred\\u{1b}[0m"), "{plain}");
    assert!(!plain.contains('\u{1b}'));
}

fn d_with_message(message: &str) -> Diagnostic {
    Diagnostic::new(
        &info(Severity::Error, "{text}", ""),
        &[("text", message.to_owned())],
    )
    .with_span(Span::new("esc.rs", 9, 14))
}
