//! The `when` language: parsing, printing, evaluation, refusals, and seeded properties against a
//! brute-force oracle.

use super::when::{Context, When};
use crate::errors::WHEN_INVALID;
use crate::test_support::Rng;

fn ctx() -> Context {
    let mut c = Context::new();
    c.set_str("panel.focused", "hierarchy");
    c.set_bool("editing", false);
    c.set_bool("play", true);
    c
}

#[test]
fn the_example_of_the_design_evaluates() {
    let when = When::parse("panel.focused == 'hierarchy' && !editing").unwrap();
    let mut c = ctx();
    assert!(when.eval(&c));
    c.set_bool("editing", true);
    assert!(!when.eval(&c));
    c.set_bool("editing", false);
    c.set_str("panel.focused", "inspector");
    assert!(!when.eval(&c));
}

#[test]
fn missing_keys_are_false_and_empty() {
    let c = Context::new();
    assert!(!When::parse("a").unwrap().eval(&c));
    assert!(When::parse("!a").unwrap().eval(&c));
    assert!(When::parse("a == ''").unwrap().eval(&c));
    assert!(When::parse("a != 'x'").unwrap().eval(&c));
}

#[test]
fn a_string_key_is_true_when_not_empty_and_a_bool_compares_as_text() {
    let mut c = Context::new();
    c.set_str("s", "x");
    c.set_bool("b", true);
    assert!(When::parse("s").unwrap().eval(&c));
    assert!(When::parse("b == 'true'").unwrap().eval(&c));
    c.set_str("s", "");
    assert!(!When::parse("s").unwrap().eval(&c));
}

#[test]
fn precedence_is_not_then_and_then_or() {
    let mut c = Context::new();
    c.set_bool("a", true);
    c.set_bool("b", false);
    c.set_bool("c", false);
    assert!(When::parse("a || b && c").unwrap().eval(&c));
    assert!(!When::parse("(a || b) && c").unwrap().eval(&c));
    assert!(When::parse("!b && !c").unwrap().eval(&c));
}

#[test]
fn printing_is_canonical_and_reads_back() {
    for text in [
        "a",
        "!a",
        "a && b || c",
        "a && (b || c)",
        "!(a || b)",
        "x == 'y' && !z",
        "k != 'two words'",
    ] {
        let when = When::parse(text).unwrap();
        assert_eq!(when.to_string(), text);
        assert_eq!(When::parse(&when.to_string()).unwrap(), when);
    }
    assert_eq!(When::parse("  a   &&b ").unwrap().to_string(), "a && b");
}

#[test]
fn bad_expressions_are_refused_with_the_coded_error() {
    for text in [
        "",
        "&&",
        "a &&",
        "a b",
        "(a",
        "a)",
        "a ==",
        "== 'x'",
        "a == b",
        "a = 'x'",
        "'x'",
        "a == 'x",
        "!",
        "a || || b",
        "1a",
        "a & b",
    ] {
        let err = When::parse(text).unwrap_err();
        assert_eq!(err.code(), WHEN_INVALID.code, "{text:?}");
    }
}

#[test]
fn nesting_is_bounded() {
    let deep = format!("{}a{}", "(".repeat(200), ")".repeat(200));
    assert_eq!(When::parse(&deep).unwrap_err().code(), WHEN_INVALID.code);
}

// ---- properties -------------------------------------------------------------------------------

/// The oracle's own tree: it knows nothing of the parser.
#[derive(Clone, Debug)]
enum Gen {
    Key(usize),
    Not(Box<Gen>),
    And(Box<Gen>, Box<Gen>),
    Or(Box<Gen>, Box<Gen>),
    Eq(usize, usize),
    Ne(usize, usize),
}

const BOOLS: [&str; 3] = ["a", "b", "c.d"]; // fixed: the boolean keys of the generator
const STRS: [&str; 2] = ["s", "t"]; // fixed: the string keys of the generator
const LITS: [&str; 3] = ["x", "y", ""]; // fixed: the literals of the generator

fn gen(rng: &mut Rng, depth: u32) -> Gen {
    let pick = if depth == 0 {
        rng.below(3)
    } else {
        rng.below(6)
    };
    match pick {
        0 => Gen::Key(rng.below(5) as usize),
        1 => Gen::Eq(rng.below(2) as usize, rng.below(3) as usize),
        2 => Gen::Ne(rng.below(2) as usize, rng.below(3) as usize),
        3 => Gen::Not(Box::new(gen(rng, depth - 1))),
        4 => Gen::And(Box::new(gen(rng, depth - 1)), Box::new(gen(rng, depth - 1))),
        _ => Gen::Or(Box::new(gen(rng, depth - 1)), Box::new(gen(rng, depth - 1))),
    }
}

fn key_name(i: usize) -> &'static str {
    if i < 3 {
        BOOLS[i]
    } else {
        STRS[i - 3]
    }
}

/// Fully parenthesised text, so the parser's precedence is not what the oracle relies on.
fn text(g: &Gen) -> String {
    match g {
        Gen::Key(i) => key_name(*i).to_owned(),
        Gen::Not(a) => format!("!({})", text(a)),
        Gen::And(a, b) => format!("({}) && ({})", text(a), text(b)),
        Gen::Or(a, b) => format!("({}) || ({})", text(a), text(b)),
        Gen::Eq(k, l) => format!("{} == '{}'", STRS[*k], LITS[*l]),
        Gen::Ne(k, l) => format!("{} != '{}'", STRS[*k], LITS[*l]),
    }
}

/// `bools` are the three boolean keys, `strs` the two string values.
fn oracle(g: &Gen, bools: [bool; 3], strs: [&str; 2]) -> bool {
    match g {
        Gen::Key(i) if *i < 3 => bools[*i],
        Gen::Key(i) => !strs[*i - 3].is_empty(),
        Gen::Not(a) => !oracle(a, bools, strs),
        Gen::And(a, b) => oracle(a, bools, strs) && oracle(b, bools, strs),
        Gen::Or(a, b) => oracle(a, bools, strs) || oracle(b, bools, strs),
        Gen::Eq(k, l) => strs[*k] == LITS[*l],
        Gen::Ne(k, l) => strs[*k] != LITS[*l],
    }
}

#[test]
fn evaluation_matches_the_brute_force_oracle_on_every_assignment() {
    for seed in 0..150 {
        let mut rng = Rng(seed);
        let g = gen(&mut rng, 4);
        let when = When::parse(&text(&g)).unwrap();
        for bits in 0..8u8 {
            for s in LITS {
                for t in LITS {
                    let bools = [bits & 1 != 0, bits & 2 != 0, bits & 4 != 0];
                    let mut c = Context::new();
                    for (n, v) in BOOLS.iter().zip(bools) {
                        c.set_bool(n, v);
                    }
                    c.set_str("s", s);
                    c.set_str("t", t);
                    assert_eq!(when.eval(&c), oracle(&g, bools, [s, t]), "seed {seed}");
                }
            }
        }
    }
}

#[test]
fn print_and_parse_round_trip_on_random_trees() {
    for seed in 0..300 {
        let mut rng = Rng(seed ^ 0xABCD);
        let g = gen(&mut rng, 5);
        let parsed = When::parse(&text(&g)).unwrap();
        let printed = parsed.to_string();
        let again = When::parse(&printed).unwrap();
        assert_eq!(again, parsed, "seed {seed}: {printed}");
        assert_eq!(again.to_string(), printed);
    }
}
