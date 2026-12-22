//! Parse and write speed of the `.atl` codec: documents of 1 KB, 100 KB and 5 MB of generated
//! entity-like data, and a layer of 100 edits. Fastest of N samples (the machine is shared, so
//! the minimum is the least disturbed run). Run with
//! `cargo bench -p atlas-format --bench format_speed`.
//! Plain `std::time` timing, no dependency.

#![expect(
    clippy::expect_used,
    reason = "Benchmark code: a failing parse or write must stop the run with a message"
)]

use std::hint::black_box;
use std::time::Instant;

use atlas_format::{
    layer_to_text, parse, parse_layer, to_text, Document, Edit, Extends, Header, Layer, Limits, Op,
};
use atlas_reflect::Value;

/// Fastest of this many timed runs per case.
const SAMPLES: usize = 15;

fn field(name: &str, value: Value) -> (String, Value) {
    (name.to_owned(), value)
}

/// One entity-like struct: ids, names, floats, integers, flags, nested lists.
fn entity(i: u64) -> Value {
    let f = i as f64;
    Value::Struct(vec![
        field("id", Value::Str(format!("ent_{i:05x}"))),
        field("name", Value::Str(format!("prop number {i}"))),
        field(
            "pos",
            Value::List(vec![
                Value::Float(f * 0.37 - 12.5),
                Value::Float(f * 1.91 + 0.125),
                Value::Float(-f * 0.003),
            ]),
        ),
        field("hp", Value::UInt(100 + i % 50)),
        field(
            "delta",
            Value::Int(-i64::from(u32::try_from(i % 17).unwrap_or(0))),
        ),
        field("solid", Value::Bool(i.is_multiple_of(3))),
        field("parent", Value::Null),
        field(
            "tags",
            Value::List(vec![
                Value::Str("static".into()),
                Value::Str("cover".into()),
            ]),
        ),
    ])
}

fn document_with(entities: u64) -> Document {
    let list = (0..entities).map(entity).collect();
    Document {
        header: Header {
            doc_type: "scene".into(),
            version: 1,
            schema: None,
        },
        value: Value::Struct(vec![
            field("title", Value::Str("bench".into())),
            field("entities", Value::List(list)),
        ]),
    }
}

/// Entities needed for about `bytes` of text.
fn document_of_size(bytes: usize) -> Document {
    let sample = to_text(&document_with(100)).expect("writes").len() / 100;
    document_with((bytes / sample).max(1) as u64)
}

fn count_values(value: &Value) -> usize {
    match value {
        Value::List(items) => 1 + items.iter().map(count_values).sum::<usize>(),
        Value::Struct(fields) => 1 + fields.iter().map(|(_, v)| count_values(v)).sum::<usize>(),
        _ => 1,
    }
}

fn layer_of(edits: usize) -> Layer {
    let span = atlas_core::Span::new("bench.atl", 0, 0);
    let mut list: Vec<Edit> = (0..edits)
        .map(|i| Edit {
            path: vec!["world".into(), format!("field{i}")],
            op: match i % 4 {
                0 => Op::Set(Value::Float(i as f64 * 0.5)),
                1 => Op::Replace(Value::List(vec![Value::UInt(i as u64), Value::Bool(true)])),
                2 => Op::Set(entity(i as u64)),
                _ => Op::Unset,
            },
            span: span.clone(),
        })
        .collect();
    list.truncate(edits);
    Layer {
        header: Header {
            doc_type: "scene".into(),
            version: 1,
            schema: None,
        },
        extends: vec![Extends {
            path: "base.atl".into(),
            span,
        }],
        edits: list,
    }
}

/// Fastest of `SAMPLES` runs, in nanoseconds; at least `repeat` calls per sample for small inputs.
fn fastest(repeat: usize, mut run: impl FnMut()) -> f64 {
    run();
    let mut best = f64::MAX;
    for _ in 0..SAMPLES {
        let start = Instant::now();
        for _ in 0..repeat {
            run();
        }
        best = best.min(start.elapsed().as_secs_f64() * 1e9 / repeat as f64);
    }
    best
}

fn report(name: &str, op: &str, bytes: usize, values: usize, ns: f64) {
    let mb_s = bytes as f64 / (ns / 1e9) / 1e6;
    let ns_value = ns / values as f64;
    println!("{name:<12} {op:<6} {bytes:>9} B {values:>8} values {mb_s:>8.1} MB/s {ns_value:>8.1} ns/value");
}

fn main() {
    let limits = Limits::default();
    let profile = if cfg!(debug_assertions) {
        "debug (NOT representative)"
    } else {
        "release"
    };
    let threads = std::thread::available_parallelism().map_or(0, std::num::NonZero::get);
    println!(
        "format_speed: profile {profile}, os {}, arch {}, logical cpus {threads}, fastest of {SAMPLES}",
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    for (name, target) in [
        ("1 KB", 1_000_usize),
        ("100 KB", 100_000),
        ("5 MB", 5_000_000),
    ] {
        let document = document_of_size(target);
        let text = to_text(&document).expect("writes");
        let values = count_values(&document.value);
        let repeat = (200_000 / text.len()).clamp(1, 1000);
        let parse_ns = fastest(repeat, || {
            black_box(parse("bench.atl", black_box(&text), &limits).expect("parses"));
        });
        report(name, "parse", text.len(), values, parse_ns);
        let write_ns = fastest(repeat, || {
            black_box(to_text(black_box(&document)).expect("writes"));
        });
        report(name, "write", text.len(), values, write_ns);
    }
    let layer = layer_of(100);
    let text = layer_to_text(&layer).expect("writes");
    let values = layer
        .edits
        .iter()
        .map(|e| match &e.op {
            Op::Set(v) | Op::Replace(v) => count_values(v),
            _ => 1,
        })
        .sum::<usize>();
    let parse_ns = fastest(200, || {
        black_box(parse_layer("bench.atl", black_box(&text), &limits).expect("parses"));
    });
    report("layer 100", "parse", text.len(), values, parse_ns);
    let write_ns = fastest(200, || {
        black_box(layer_to_text(black_box(&layer)).expect("writes"));
    });
    report("layer 100", "write", text.len(), values, write_ns);
}
