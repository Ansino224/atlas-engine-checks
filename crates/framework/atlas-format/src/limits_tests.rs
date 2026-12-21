//! Tests of the limits a caller passes per read: the strict default for untrusted text and the
//! limits sized for a number of scene entities.

use crate::{parse, Limits};

/// A document with `values` values in all: a list of `values - 1` zeros.
fn values(values: usize) -> String {
    let mut text = String::from("//! atlas config 1\n[");
    for at in 0..values.saturating_sub(1) {
        if at > 0 {
            text.push(',');
        }
        text.push('0');
    }
    text.push_str("]\n");
    text
}

#[test]
fn limits_for_project_accept_one_million_entities() {
    let project = Limits::project();
    assert_eq!(project, Limits::for_entities(Limits::PROJECT_ENTITIES));
    assert_eq!(Limits::PROJECT_ENTITIES, 1_000_000);
    // The flat measurement scene uses about 15 values and 170 bytes per entity; a project scene
    // of one million such entities fits with room for richer entities.
    assert!(project.max_items >= 1_000_000 * 15, "{project:?}");
    assert!(project.max_bytes >= 1_000_000 * 170, "{project:?}");
    assert_eq!(
        project.max_items,
        Limits::PROJECT_ENTITIES * Limits::VALUES_PER_ENTITY
    );
    assert_eq!(
        project.max_bytes,
        Limits::PROJECT_ENTITIES * Limits::BYTES_PER_ENTITY
    );
    // The bounds of one value stay those of the default.
    let strict = Limits::default();
    assert_eq!(project.max_depth, strict.max_depth);
    assert_eq!(project.max_string, strict.max_string);
    assert_eq!(project.max_number, strict.max_number);
    assert_eq!(project.max_name, strict.max_name);
    // A document just over the default's count of values is read.
    let text = values(strict.max_items + 1);
    assert!(parse("t", &text, &project).is_ok());
}

#[test]
fn limits_default_still_refuses_over_the_strict_value_where_used() {
    let strict = Limits::default();
    assert_eq!(strict.max_items, 1 << 20);
    assert_eq!(strict.max_bytes, 16 << 20);
    assert!(parse("t", &values(strict.max_items), &strict).is_ok());
    let refused = parse("t", &values(strict.max_items + 1), &strict)
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
    assert!(
        refused.contains("ATL-FORMAT-0002") && refused.contains("1048576 values"),
        "{refused}"
    );
}

#[test]
fn limits_for_entities_scale_and_never_go_under_the_default() {
    let strict = Limits::default();
    // Few entities: never stricter than the default.
    assert_eq!(Limits::for_entities(0), strict);
    assert_eq!(Limits::for_entities(1), strict);
    // Exactly where the per-entity budget reaches the default, and one entity past it.
    let edge = strict.max_items / Limits::VALUES_PER_ENTITY;
    assert_eq!(Limits::for_entities(edge).max_items, strict.max_items);
    assert_eq!(
        Limits::for_entities(edge + 1).max_items,
        strict.max_items + Limits::VALUES_PER_ENTITY
    );
    let edge = strict.max_bytes / Limits::BYTES_PER_ENTITY;
    assert_eq!(Limits::for_entities(edge).max_bytes, strict.max_bytes);
    assert_eq!(
        Limits::for_entities(edge + 1).max_bytes,
        strict.max_bytes + Limits::BYTES_PER_ENTITY
    );
    // Many: the budget grows with the count, and an absurd count saturates instead of wrapping.
    let ten = Limits::for_entities(10_000_000);
    assert_eq!(ten.max_items, 10_000_000 * Limits::VALUES_PER_ENTITY);
    assert_eq!(Limits::for_entities(usize::MAX).max_items, usize::MAX);
    assert_eq!(Limits::for_entities(usize::MAX).max_bytes, usize::MAX);
}
