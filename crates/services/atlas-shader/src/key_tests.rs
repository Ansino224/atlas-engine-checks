//! The key of a pipeline: every field is in it, none over another, and the compiler version it
//! names is the one of the build.

use std::collections::BTreeSet;

use crate::{PipelineKey, COMPILER};

const KEY: PipelineKey = PipelineKey {
    shader: 0x0123_4567_89ab_cdef,
    options: 5,
    compiler: 9,
    vertex: 0b1000_0000_0000_0011,
    pass: 3,
    blend: 1,
    cull: 2,
    frame: 17,
    color: 4,
    depth: 6,
    samples: 8,
};

#[test]
fn key_changes_when_any_field_changes() {
    let edits: [fn(&mut PipelineKey); 11] = [
        |k| k.shader ^= 1 << 63,
        |k| k.options ^= 1 << 31,
        |k| k.compiler ^= 1,
        |k| k.vertex ^= 1 << 15,
        |k| k.pass ^= 8,
        |k| k.blend ^= 2,
        |k| k.cull ^= 2,
        |k| k.frame ^= 32,
        |k| k.color ^= 128,
        |k| k.depth ^= 128,
        |k| k.samples ^= 16,
    ];
    let mut seen = BTreeSet::from([KEY.words().unwrap()]);
    for (index, edit) in edits.iter().enumerate() {
        let mut other = KEY;
        edit(&mut other);
        assert!(seen.insert(other.words().unwrap()), "field {index}");
    }
    assert_eq!(KEY.words().unwrap(), KEY.words().unwrap());
}

#[test]
fn a_value_over_its_bits_is_refused_and_not_put_over_the_next_field() {
    type Edit = fn(&mut PipelineKey);
    let edits: [(&str, Edit); 5] = [
        ("pass", |k| k.pass = 16),
        ("blend", |k| k.blend = 4),
        ("cull", |k| k.cull = 4),
        ("frame", |k| k.frame = 64),
        ("samples", |k| k.samples = 32),
    ];
    for (name, edit) in edits {
        let mut key = KEY;
        edit(&mut key);
        assert!(key.words().unwrap_err().to_string().contains(name));
    }
}

#[test]
fn the_compiler_version_is_the_one_of_the_build() {
    let lock = include_str!("../../../../Cargo.lock");
    let at = lock.find("name = \"naga\"").unwrap();
    let version = lock[at..].split('"').nth(3).unwrap();
    assert!(COMPILER.ends_with(&format!("naga {version}")), "{COMPILER}");
}
