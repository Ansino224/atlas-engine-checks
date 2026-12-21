//! Fuzz-lite for every public reader of untrusted text: the document parser, the layer parser
//! and the `extends` / `use` resolution. Properties: no panic, only coded `ATL-FORMAT-*` errors,
//! bounded time, and `write(parse(x))` parses again to the same value.

use std::time::{Duration, Instant};

use atlas_core::fuzz::{mutate, mutations};
use atlas_core::Result;

use crate::{
    layer_to_text, parse, parse_layer, resolve, to_text, ComposeLimits, Limits, MemorySource,
};

/// Damaged copies per corpus entry and entry point; keeps the whole module near a second.
// fixed: test budget, the module must stay far below 5 s in the default test profile
const COPIES: u64 = 6000;

/// Generous wall limit for one input in the default (unoptimised) test profile.
// fixed: a hang shows as seconds, an honest slow input takes milliseconds
const WALL: Duration = Duration::from_secs(2);

const DOCUMENTS: &[&str] = &[
    "//! atlas config 1\n{ gravity: 9.81, name: \"arena\", tags: [\"a\", \"b\"], nested: { n: -3, on: true, none: null } }\n",
    "//! atlas scene 2 schema=0f2e9c4a1d7b3e68\n{\n  props: [\n    { id: \"rock1\", hp: 5, pos: [1.5, -2.0e3, 0.0] },\n    { id: \"rock2\", hp: 3, pos: [0.0, 0.0, 0.0] },\n  ],\n  title: \"line\\nbreak \\\"quoted\\\"\",\n}\n",
    "//! atlas config 1\n[1, 2, 3, 18446744073709551615, -9223372036854775808, 1e308]\n",
];

const LAYERS: &[&str] = &[
    "//! atlas config 1\nextends \"base.atl\"\n{\n  gfx.quality: \"low\",\n  gfx: { vsync: false },\n  replace tags: [\"a\"],\n  unset engine.threads,\n}\n",
    "//! atlas config 1\nextends \"base.atl\"\n{\n  props[rock1].hp: 7,\n  props[rock3]: { id: \"rock3\", hp: 1 },\n  props[rock4]: before rock1 { id: \"rock4\" },\n  props[rock5]: after rock2 { id: \"rock5\" },\n  props[rock6]: at 0 { id: \"rock6\" },\n  unset props[rock2],\n}\n",
    "//! atlas config 1\n{ flock: use \"frag.atl\" { count: 5, name: \"x\" }, other: 1 }\n",
];

const BASE: &str = "//! atlas config 1\n{ gfx: { quality: \"high\", vsync: true }, tags: [\"x\", \"y\"], engine: { threads: 4 }, props: [{ id: \"rock1\", hp: 1 }, { id: \"rock2\", hp: 2 }] }\n";
const FRAGMENT: &str =
    "//! atlas config 1\n{ count: 10, seed: 1, name: \"boids\", extra: { a: [1, 2] } }\n";

fn coded<T>(what: &str, input: &[u8], result: &Result<T>) {
    if let Err(error) = result {
        let code = error.code().to_string();
        assert!(
            code.starts_with("ATL-FORMAT-"),
            "{what}: error {code} is not an ATL-FORMAT code for {:?}",
            String::from_utf8_lossy(input)
        );
    }
}

/// Runs of one input before a slow one fails: a loaded machine can stall a single run past
/// [`WALL`], while a real hang or a quadratic path is slow every time.
const RUNS: usize = 3;

/// Runs `run` and claims it takes less than [`WALL`]: a run over the limit is measured again,
/// and the fastest of [`RUNS`] runs must be under it (the bound itself is never widened).
fn timed<T>(what: &str, input: &[u8], run: impl Fn() -> T) -> T {
    let mut fastest = Duration::MAX;
    for _ in 0..RUNS {
        let start = Instant::now();
        let out = run();
        let took = start.elapsed();
        if took < WALL {
            return out;
        }
        fastest = fastest.min(took);
    }
    panic!(
        "{what}: fastest of {RUNS} runs took {fastest:?} for {:?}",
        String::from_utf8_lossy(input)
    );
}

/// Adversarial inputs the byte mutations rarely produce.
fn handmade() -> Vec<Vec<u8>> {
    let header = "//! atlas config 1\n";
    let mut out: Vec<Vec<u8>> = Vec::new();
    for depth in [10_usize, 63, 64, 65, 1000, 20_000] {
        out.push(format!("{header}{}{}\n", "[".repeat(depth), "]".repeat(depth)).into_bytes());
        out.push(
            format!("{header}{}1{}\n", "{ a: ".repeat(depth), " }".repeat(depth)).into_bytes(),
        );
        out.push(format!("{header}{}\n", "[".repeat(depth)).into_bytes());
    }
    for digits in [20_usize, 64, 65, 5000] {
        let nines = "9".repeat(digits);
        out.push(format!("{header}{{ n: {nines} }}\n").into_bytes());
        out.push(format!("{header}{{ n: -{nines}.0e{nines} }}\n").into_bytes());
    }
    out.push(format!("{header}{{ n: 1e999999999999 }}\n").into_bytes());
    out.push(format!("{header}{{ n: 0.{} }}\n", "0".repeat(400)).into_bytes());
    out.push(DOCUMENTS[0].replace('\n', "\r\n").into_bytes());
    out.push(LAYERS[0].replace('\n', "\r\n").into_bytes());
    out.push(format!("{header}{{ a: \"x\0y\" }}\0\n").into_bytes());
    out.push(b"\0\0\0".to_vec());
    out.push(Vec::new());
    out.push(b"//! atlas config 1".to_vec());
    out.push(vec![0xff, 0xfe, b'/', b'/', b'!', 0xc3]);
    out.push(format!("{header}{{ a: \"{}\" }}\n", "x".repeat(200_000)).into_bytes());
    out.push(format!("{header}{}\n", "a.".repeat(5000)).into_bytes());
    out
}

fn inputs(corpus: &[&str]) -> Vec<Vec<u8>> {
    let mut all = handmade();
    for sample in corpus {
        all.push(sample.as_bytes().to_vec());
        all.extend(mutations(sample.as_bytes(), COPIES));
    }
    all
}

/// Text view of the bytes: invalid UTF-8 reaches the readers lossily, as every entry takes `&str`.
fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn the_document_parser_survives_damage_and_round_trips() {
    let limits = Limits::default();
    let mut read = 0_u32;
    for bytes in inputs(DOCUMENTS) {
        let t = text(&bytes);
        let result = timed("parse", &bytes, || parse("f.atl", &t, &limits));
        coded("parse", &bytes, &result);
        if let Ok(document) = result {
            read += 1;
            let written = to_text(&document).expect("a parsed document can be written");
            let again = parse("f.atl", &written, &limits).expect("the written text parses");
            assert_eq!(again.value, document.value, "round trip changed {t:?}");
            assert_eq!(again.header, document.header, "header changed for {t:?}");
        }
    }
    assert!(read > 300, "only {read} inputs parsed: corpus too harsh");
}

#[test]
fn the_layer_parser_survives_damage_and_round_trips() {
    let limits = Limits::default();
    let mut read = 0_u32;
    let corpus: Vec<&str> = LAYERS.iter().chain(DOCUMENTS).copied().collect();
    for bytes in inputs(&corpus) {
        let t = text(&bytes);
        let result = timed("parse_layer", &bytes, || parse_layer("f.atl", &t, &limits));
        coded("parse_layer", &bytes, &result);
        if let Ok(layer) = result {
            read += 1;
            let written = layer_to_text(&layer).expect("a parsed layer can be written");
            let again = parse_layer("f.atl", &written, &limits).expect("written layer parses");
            assert_eq!(again, layer, "round trip changed {t:?}");
        }
    }
    assert!(read > 300, "only {read} inputs parsed: corpus too harsh");
}

fn memory(files: &[(&str, String)]) -> MemorySource {
    MemorySource(
        files
            .iter()
            .map(|(name, body)| ((*name).to_owned(), body.clone()))
            .collect(),
    )
}

#[test]
fn extends_and_use_resolution_survive_a_damaged_file() {
    let limits = Limits::default();
    let compose = ComposeLimits::default();
    let mut resolved = 0_u32;
    // Which file is damaged: the layer that extends / uses, its parent, or the fragment.
    for (layer_index, layer) in LAYERS.iter().enumerate() {
        for target in 0..3_u32 {
            for seed in 0..(COPIES / 3) {
                let damage = |sample: &str, which: u32| {
                    if which == target {
                        text(&mutate(sample.as_bytes(), seed))
                    } else {
                        sample.to_owned()
                    }
                };
                let files = memory(&[
                    ("main.atl", damage(layer, 0)),
                    ("base.atl", damage(BASE, 1)),
                    ("frag.atl", damage(FRAGMENT, 2)),
                ]);
                let label = format!("resolve layer {layer_index} target {target} seed {seed}");
                let result = timed(&label, label.as_bytes(), || {
                    resolve(&files, "main.atl", &limits, &compose)
                });
                coded(&label, label.as_bytes(), &result);
                if let Ok(document) = result {
                    resolved += 1;
                    let written = to_text(&document).expect("a resolved document can be written");
                    let again = parse("r.atl", &written, &limits).expect("written text parses");
                    assert_eq!(again.value, document.value, "{label}: round trip changed");
                }
            }
        }
    }
    assert!(resolved > 300, "only {resolved} resolutions succeeded");
}

#[test]
fn resolution_refuses_hostile_paths_and_shapes_with_codes() {
    let limits = Limits::default();
    let compose = ComposeLimits::default();
    let hostile = [
        "../x.atl",
        "/etc/passwd",
        "a\\b.atl",
        "C:/x.atl",
        "a\0b.atl",
        "a//b.atl",
        "",
        "./",
        "base.atl/..",
    ];
    for path in hostile {
        let main = format!("//! atlas config 1\nextends {path:?}\n{{ a: 1 }}\n");
        let files = memory(&[("main.atl", main.clone()), ("base.atl", BASE.to_owned())]);
        let result = resolve(&files, "main.atl", &limits, &compose);
        coded("extends path", main.as_bytes(), &result);
        let use_main = format!("//! atlas config 1\n{{ a: use {path:?} }}\n");
        let files = memory(&[
            ("main.atl", use_main.clone()),
            ("base.atl", BASE.to_owned()),
        ]);
        let result = resolve(&files, "main.atl", &limits, &compose);
        coded("use path", use_main.as_bytes(), &result);
    }
    let cycle = memory(&[
        (
            "a.atl",
            "//! atlas config 1\nextends \"b.atl\"\n{ x: 1 }\n".into(),
        ),
        (
            "b.atl",
            "//! atlas config 1\nextends \"a.atl\"\n{ y: 1 }\n".into(),
        ),
    ]);
    let result = timed("cycle", b"cycle", || {
        resolve(&cycle, "a.atl", &limits, &compose)
    });
    assert!(result.is_err());
    coded("cycle", b"cycle", &result);
    let chain: Vec<(String, String)> = (0..400)
        .map(|i| {
            (
                format!("f{i}.atl"),
                format!(
                    "//! atlas config 1\nextends \"f{}.atl\"\n{{ v{i}: {i} }}\n",
                    i + 1
                ),
            )
        })
        .collect();
    let files = MemorySource(chain.into_iter().collect());
    let result = timed("chain", b"chain", || {
        resolve(&files, "f0.atl", &limits, &compose)
    });
    assert!(result.is_err(), "a chain above the limit is refused");
    coded("chain", b"chain", &result);
}
