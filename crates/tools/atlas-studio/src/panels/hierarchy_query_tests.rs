//! The query of the hierarchy's filter (HO-5, hierarchy-organisation 5.1): what each term keeps,
//! quotes and negation, and a parser that takes any text.

use std::collections::{BTreeMap, BTreeSet};

use atlas_core::Severity;
use atlas_project::EntityRow;
use atlas_reflect::Value;

use super::super::index::{IndexCache, TreeIndex};
use super::super::row_list::tests::entity_rows;
use super::{lower_is, Finder, Key, Query, State, Term, Test};

const SCENE: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_world\", name: \"World\", Folder: {} },
    { id: \"ent_crate1\", name: \"Crate 1 m\", Look: { shape: \"cuboid\" }, RigidBody: { kind: \"dynamic\" } },
    { id: \"ent_crate2\", name: \"Crate 2 m\", RigidBody: { kind: \"dynamic\" }, Spawn: {} },
    { id: \"ent_wall01\", name: \"Wall\", Collider: { radius: 1.0 } },
    { id: \"ent_lights\", name: \"Lighting\", Folder: {} },
    { id: \"ent_lamp01\", name: \"Lamp\", Light: { kind: \"point\" } },
    { id: \"ent_eye001\", name: \"Eye\", Camera: { priority: 1 } },
  ],
  relations: [
    { kind: \"parent\", from: \"ent_crate1\", to: \"ent_world\" },
    { kind: \"parent\", from: \"ent_crate2\", to: \"ent_world\" },
    { kind: \"parent\", from: \"ent_wall01\", to: \"ent_crate2\" },
    { kind: \"parent\", from: \"ent_lamp01\", to: \"ent_lights\" },
  ],
}
";

/// The scene of the feature lab.
const LAB: &str = include_str!("../../../../../samples/feature-lab/scenes/lab.atl");

/// The names `query` finds, in tree order: `ent_crate1` hidden, `ent_wall01` locked,
/// `ent_lamp01` with a warning, `ent_eye001` selected.
fn found(query: &str) -> Vec<String> {
    let entities = entity_rows(SCENE);
    let problems = BTreeMap::from([("ent_lamp01", Severity::Warning)]);
    let index = TreeIndex::build(&entities, &problems);
    let is = |state: State, id: &str| match state {
        State::Hidden => id == "ent_crate1",
        State::Locked => id == "ent_wall01",
        State::Selected => id == "ent_eye001",
        State::Problem | State::Prefab => false,
    };
    let found = Query::parse(query).find(&index, &is, None);
    let nodes = index.nodes();
    found
        .iter()
        .map(|at| index.name(&nodes[*at]).to_owned())
        .collect()
}

#[test]
fn every_term_must_match() {
    assert_eq!(found("crate"), ["Crate 1 m", "Crate 2 m"]);
    assert_eq!(found("CRATE 2"), ["Crate 2 m"]);
    assert_eq!(found("2 crate"), ["Crate 2 m"], "in any order");
    assert_eq!(found("ent_crate"), ["Crate 1 m", "Crate 2 m"], "the id too");
    assert_eq!(found("crate t:light"), [""; 0]);
    assert_eq!(found("crate c:look"), ["Crate 1 m"]);
    assert_eq!(found("").len(), 7, "no term keeps everything");
}

#[test]
fn type_component_tag_state_and_in_terms() {
    assert_eq!(found("t:light"), ["Lamp"]);
    assert_eq!(found("t:Light,camera"), ["Lamp", "Eye"]);
    assert_eq!(
        found("t:physics"),
        ["Crate 2 m", "Wall"],
        "the drawn crate is not"
    );
    assert_eq!(found("t:phys"), ["Crate 2 m", "Wall"], "while it is typed");
    assert_eq!(found("c:rigid"), ["Crate 1 m", "Crate 2 m"]);
    assert_eq!(found("c:body"), [""; 0], "from the start of its name");
    assert_eq!(found("tag:spawn"), ["Crate 2 m"]);
    assert_eq!(found("tag:RigidBody"), [""; 0], "it has fields");
    assert_eq!(found("is:hidden"), ["Crate 1 m"]);
    assert_eq!(found("is:locked"), ["Wall"]);
    assert_eq!(found("is:problem"), ["Lamp"]);
    assert_eq!(found("is:selected"), ["Eye"]);
    assert_eq!(found("is:prefab"), [""; 0]);
    assert_eq!(
        found("in:world"),
        ["Crate 1 m", "Crate 2 m", "Wall"],
        "at any depth"
    );
    assert_eq!(found("in:\"crate 2 m\""), ["Wall"]);
    assert_eq!(
        found("t: c: is:"),
        found(""),
        "a key alone keeps everything"
    );
}

#[test]
fn minus_negates_any_term() {
    assert_eq!(found("-crate").len(), 5);
    assert_eq!(found("crate -2"), ["Crate 1 m"]);
    assert_eq!(found("c:rigid -c:look"), ["Crate 2 m"]);
    assert_eq!(found("-t:folder,drawn,physics"), ["Lamp", "Eye"]);
    assert_eq!(found("in:world -is:hidden -is:locked"), ["Crate 2 m"]);
    assert_eq!(found("-\"crate 1\" crate"), ["Crate 2 m"]);
}

#[test]
fn quoted_words_keep_spaces() {
    assert_eq!(found("\"Crate 1 m\""), ["Crate 1 m"]);
    assert_eq!(found("\"1 crate\""), [""; 0]);
    assert_eq!(
        found("\"crate 1"),
        ["Crate 1 m"],
        "a quote left open runs to the end"
    );
    let words = Query::parse("\"t:light\" \"-x\" Sign: - \"\"").terms;
    let words: Vec<_> = words.iter().map(|t| (&t.test, t.not)).collect();
    let word = |w: &str| Test::Word(w.to_owned());
    assert_eq!(
        words,
        [
            (&word("t:light"), false),
            (&word("-x"), false),
            (&word("Sign:"), false),
            (&word("-"), false)
        ],
        "a quoted text is no key, and a name may end in a colon"
    );
}

#[test]
fn unknown_key_is_a_warning_chip_and_skipped() {
    // What the chip says is in `hierarchy_filter_tests`; here: it filters nothing.
    for text in ["foo:bar", "is:round", "t:ghost", "-foo:bar"] {
        let query = Query::parse(text);
        assert!(query.terms[0].is_unknown(), "{text}");
        assert_eq!(found(text).len(), 7, "{text}");
    }
    assert_eq!(found("foo:bar crate -2"), ["Crate 1 m"]);
    assert!(!Query::parse("t:light").terms[0].is_unknown());
    assert!(!Query::parse("c:Nothing").terms[0].is_unknown());
}

/// Own xorshift generator (no dependency).
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }

    fn text(&mut self, alphabet: &[char], most: usize) -> String {
        let n = self.below(most + 1);
        (0..n)
            .map(|_| alphabet[self.below(alphabet.len())])
            .collect()
    }
}

/// What makes the parser work: its own marks, its keys' letters and wide characters.
const ALPHABET: [char; 16] = [
    ' ', '\t', '"', ':', ',', '-', 't', 'c', 'i', 's', 'n', 'A', '1', '\u{e9}', '\u{6728}',
    '\u{a0}', // lang-ignore
];

#[test]
fn parse_then_print_keeps_the_terms() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for _ in 0..20_000 {
        let text = rng.text(&ALPHABET, 24);
        let query = Query::parse(&text);
        let printed = query.to_string();
        assert_eq!(Query::parse(&printed), query, "{text:?} as {printed:?}");
    }
    let query = Query::parse("T:light  -c:Look   \"Crate 1 m\"");
    assert_eq!(query.to_string(), "t:light -c:Look \"Crate 1 m\"");
}

#[test]
fn parser_never_fails_on_any_text() {
    let mut rng = Rng(0xD1B5_4A32_D192_ED03);
    let mut texts: Vec<String> = (0..5_000).map(|_| rng.text(&ALPHABET, 40)).collect();
    let any = |rng: &mut Rng| char::from_u32(rng.below(0x11_0000) as u32).unwrap_or('\u{fffd}');
    texts.extend((0..5_000).map(|_| (0..12).map(|_| any(&mut rng)).collect()));
    for text in texts {
        let query = Query::parse(&text);
        for mark in query.marks("Crate 1 \u{e9} \u{6728}") {
            assert!("Crate 1 \u{e9} \u{6728}".get(mark).is_some(), "{text:?}");
        }
        let (chips, rest) = Query::take_finished(&text);
        // Nothing is lost: the chips and what stays have the terms of the text.
        let mut terms = chips;
        terms.extend(Query::parse(&rest).terms);
        let sorted = |mut t: Vec<Term>| {
            t.sort_by_key(|t| format!("{t:?}"));
            t
        };
        assert_eq!(sorted(terms), sorted(Query::parse(&text).terms), "{text:?}");
    }
}

#[test]
fn a_finished_key_term_leaves_the_text() {
    let take = |text: &str| {
        let (chips, rest) = Query::take_finished(text);
        (Query { terms: chips }.to_string(), rest)
    };
    let said = |chips: &str, rest: &str| (chips.to_owned(), rest.to_owned());
    assert_eq!(take("t:light"), said("", "t:light"), "still typed");
    assert_eq!(take("t:light "), said("t:light", ""));
    assert_eq!(take("crate t:light lamp"), said("t:light", "crate lamp"));
    assert_eq!(take("-c:Look foo:bar x "), said("-c:Look foo:bar", "x "));
    assert_eq!(
        take("t: light"),
        said("", "t: light"),
        "a key with no value waits"
    );
    assert_eq!(take("in:\"a b\" "), said("in:\"a b\"", ""));
    assert_eq!(
        take("in:\"a b "),
        said("", "in:\"a b "),
        "the quote is open"
    );
}

#[test]
fn marks_are_the_letters_of_the_words() {
    let marks = |q: &str, name: &str| -> Vec<String> {
        let of = Query::parse(q).marks(name);
        of.into_iter().map(|r| name[r].to_owned()).collect()
    };
    assert_eq!(marks("RA", "Crate rack"), ["ra", "ra"]);
    assert_eq!(marks("crate rate", "Crate 1"), ["Crate"], "joined");
    assert_eq!(marks("cr ate", "Crate 1"), ["Crate"], "they touch");
    assert_eq!(marks("-crate t:light", "Crate"), [""; 0]);
}

#[test]
fn the_feature_lab_filters_by_kind_component_and_problem() {
    // The proof of HO-5: the rows are the matches and the rows above them, and no more.
    // Every body of the lab is drawn, so a few lose their look here.
    let mut entities = entity_rows(LAB);
    let drawn = |e: &&mut EntityRow| e.fields.iter().any(|(n, _)| n == "RigidBody");
    for e in entities.iter_mut().filter(drawn).take(12) {
        e.fields.retain(|(n, _)| n != "Look");
    }
    let query = Query::parse("t:physics -c:Look is:problem");
    let is_physics = |e: &EntityRow| {
        let has = |start: &str| e.fields.iter().any(|(n, _)| n.starts_with(start));
        (has("RigidBody") || has("Collider")) && !has("Look")
    };
    let all: Vec<&str> = entities.iter().map(|e| e.id.as_str()).collect();
    let problems: BTreeMap<&str, Severity> = all
        .iter()
        .enumerate()
        .filter(|(i, _)| i % 3 != 0)
        .map(|(_, id)| (*id, Severity::Warning))
        .collect();
    let mut cache = IndexCache::default();
    let text = atlas_history::Hash::of(b"lab");
    let _ = cache.index(&entities, 0, text, &problems);
    let index = TreeIndex::build(&entities, &problems);
    let found = query.find(&index, &|_, _| false, None);
    let nodes = index.nodes();
    let of = |at: &usize| &entities[nodes[*at].entity()];
    assert!(!found.is_empty());
    for at in &found {
        assert!(problems.contains_key(of(at).id.as_str()));
        assert!(!of(at).fields.iter().any(|(n, _)| n.starts_with("Look")));
    }
    let kinds = Query::parse("t:physics").find(&index, &|_, _| false, None);
    assert!(!kinds.is_empty() && kinds.iter().all(|at| is_physics(of(at))));
    let shown = cache.found(&BTreeSet::new(), &found);
    let mut want: BTreeSet<&str> = BTreeSet::new();
    for at in &found {
        let mut up = Some(of(at).id.as_str());
        while let Some(id) = up {
            want.insert(id);
            let row = entities.iter().find(|e| e.id == id);
            up = row.and_then(|e| e.parent.as_deref());
        }
    }
    assert_eq!(shown.ids().collect::<BTreeSet<_>>(), want);
    assert_eq!(shown.found(), Some(found.len()));
}

#[test]
fn keys_have_their_words() {
    for key in Key::ALL {
        let query = Query::parse(&format!("{}:x ", key.word()));
        assert_eq!(query.terms[0].test, Test::Keyed(key, "x".to_owned()));
    }
}

#[test]
fn a_component_is_told_by_its_lowercase_name() {
    let names = [
        "RigidBody",
        "rigidbody",
        "Rigid",
        "",
        "\u{c1}rea",
        "\u{212a}ey",
        "KEY",
    ]; // lang-ignore
    let texts = [
        "rigidbody",
        "rigid",
        "r",
        "",
        "\u{e1}rea",
        "\u{e1}",
        "key",
        "k",
        "body",
    ]; // lang-ignore
    for name in names {
        for text in texts {
            let low = name.to_lowercase();
            assert_eq!(lower_is(name, text, true), low == text, "{name} {text}");
            let starts = low.starts_with(text);
            assert_eq!(lower_is(name, text, false), starts, "{name} {text}");
        }
    }
}

#[test]
fn a_longer_query_tests_only_what_the_last_one_found() {
    let entities = entity_rows(LAB);
    let index = TreeIndex::build(&entities, &BTreeMap::new());
    let all = index.nodes().len();
    let mut finder = Finder::default();
    let mut ask = |text: &str, built: u64| {
        let query = Query::parse(text);
        let found = finder.find(&query, &index, built, &|_, _| false);
        let whole = query.find(&index, &|_, _| false, None);
        assert_eq!(found, whole, "{text}");
        (finder.tested, found.len())
    };
    let (tested, kind) = ask("t:drawn", 1);
    assert!(
        tested == all && 0 < kind && kind < all,
        "a new query tests all"
    );
    assert_eq!(ask("t:drawn", 1).0, 0, "the same one tests nothing");
    let (tested, crates) = ask("t:drawn c", 1);
    assert_eq!(tested, kind, "one more term");
    assert_eq!(ask("t:drawn cr", 1).0, crates, "a longer word");
    assert_eq!(ask("t:drawn c", 1).0, all, "a shorter one starts again");
    let (_, bodies) = ask("c:r", 1);
    assert_eq!(ask("c:rigid", 1).0, bodies, "a longer component");
    assert_eq!(ask("c:look", 1).0, all, "another component");
    assert_eq!(ask("-c:look", 1).0, all);
    assert_eq!(ask("-c:looks", 1).0, all, "what a negation keeps grows");
    assert_eq!(ask("-c:looks", 2).0, all, "another index starts again");
    let _ = ask("crate is:hidden", 2);
    assert_eq!(ask("crates is:hidden", 2).1, 0);
}

#[test]
fn a_finder_finds_what_a_whole_search_finds() {
    const PARTS: [&str; 14] = [
        "c",
        "cr",
        "crate",
        "-crate",
        "-c",
        "t:d",
        "t:drawn",
        "c:l",
        "c:look",
        "-c:look",
        "is:hidden",
        "-is:locked",
        "in:world",
        "t:nothing",
    ];
    let entities = entity_rows(LAB);
    let index = TreeIndex::build(&entities, &BTreeMap::new());
    let mut finder = Finder::default();
    let mut seed = 0x2545_F491_4F6C_DD1D_u64;
    let mut below = |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n) as usize
    };
    let mut words: Vec<&str> = Vec::new();
    for step in 0..400 {
        if below(3) == 0 && !words.is_empty() {
            let gone = below(words.len() as u64);
            words.remove(gone);
        } else if words.len() < 4 {
            words.push(PARTS[below(PARTS.len() as u64)]);
        }
        // Who is hidden and locked changes with no change of the scene.
        let turn = below(3);
        let is = |state: State, id: &str| id.len() % 3 == turn || state == State::Locked;
        let query = Query::parse(&words.join(" "));
        let found = finder.find(&query, &index, 1, &is);
        let whole = query.find(&index, &is, None);
        assert_eq!(found, whole, "step {step}: {words:?}");
    }
}

#[test]
fn a_component_term_finds_the_same_rows_as_before() {
    // What the terms found before the index kept the components: a look at every entity.
    let looked = |entities: &[EntityRow], index: &TreeIndex, term: &str| -> Vec<usize> {
        let (not, rest) = match term.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, term),
        };
        let (key, value) = rest.split_once(':').expect("a key");
        let value = value.to_lowercase();
        let has = |e: &EntityRow| {
            e.fields.iter().any(|(name, field)| match field {
                Value::Struct(fields) if key == "tag" => {
                    fields.is_empty() && name.to_lowercase() == value
                }
                Value::Struct(_) => name.to_lowercase().starts_with(&value),
                _ => false,
            })
        };
        let nodes = index.nodes().iter().enumerate();
        nodes
            .filter(|(_, n)| has(&entities[n.entity()]) != not)
            .map(|(at, _)| at)
            .collect()
    };
    let part = |name: &str, field: Value| (name.to_owned(), field);
    let full = || Value::Struct(vec![part("x", Value::Float(1.0))]);
    let empty = || Value::Struct(Vec::new());
    let mut odd = entity_rows(LAB);
    for (i, e) in odd.iter_mut().enumerate() {
        match i % 7 {
            0 => e.fields.clear(),
            // The same name in two neighbours, empty in the first and with fields in the second.
            1 => e.fields = vec![part("RigidBody", empty())],
            2 => e.fields = vec![part("RigidBody", full())],
            // A field of that name that is no component, and a name twice.
            3 => e.fields = vec![part("RigidBody", Value::Bool(true))],
            4 => e.fields = vec![part("RIGID", full()), part("RIGID", empty())],
            5 => e.fields.push(part("\u{c1}rea", empty())), // lang-ignore
            _ => e.fields.push(part("rigidbody", full())),
        }
    }
    for entities in [entity_rows(LAB), odd, Vec::new()] {
        let index = TreeIndex::build(&entities, &BTreeMap::new());
        for term in [
            "c:rigid",
            "c:RigidBody",
            "-c:rigid",
            "c:look",
            "c:transform",
            "c:nothing",
            "c:\u{e1}", // lang-ignore
            "tag:rigidbody",
            "tag:rigid",
            "-tag:rigid",
        ] {
            let found = Query::parse(term).find(&index, &|_, _| false, None);
            assert_eq!(found, looked(&entities, &index, term), "{term}");
        }
    }
}
