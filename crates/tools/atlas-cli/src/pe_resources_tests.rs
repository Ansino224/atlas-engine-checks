//! The resource tables: what is written is read back, in the order Windows searches them, and a
//! damaged table gives `None` or a result, never a panic, and never more than the file holds.

use proptest::prelude::*;

use super::{read, section, Id, Resource};
use crate::pe::tests::{image, put};
use crate::pe_edit::{edit, Subsystem};

fn id() -> impl Strategy<Value = Id> {
    prop_oneof![
        any::<u16>().prop_map(Id::Number),
        prop::collection::vec(1_u16..0xd800, 1..6).prop_map(Id::Text),
    ]
}

fn resource() -> impl Strategy<Value = Resource> {
    (
        id(),
        id(),
        any::<u16>(),
        prop::collection::vec(any::<u8>(), 0..40),
    )
        .prop_map(|(kind, name, language, bytes)| Resource {
            kind,
            name,
            language,
            bytes,
        })
}

fn word(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

#[test]
fn an_image_without_the_table_has_no_resources() {
    assert_eq!(read(&image("a.dll")), Some(Vec::new()));
    assert_eq!(read(b"MZ"), None);
}

#[test]
fn the_tables_are_in_the_order_windows_searches() {
    let make = |kind: Id, name: Id| Resource {
        kind,
        name,
        language: 1033,
        bytes: vec![1, 2, 3],
    };
    let resources = [
        make(Id::Number(24), Id::Number(1)),
        make(Id::Number(3), Id::Number(2)),
        make(Id::Text(vec![0x5a]), Id::Number(9)),
        make(Id::Number(3), Id::Number(1)),
    ];
    let bytes = section(&resources, 0x3000).unwrap();
    // One named kind and two numbered, the named first.
    assert_eq!(word(&bytes, 12), 2 << 16 | 1);
    assert_ne!(word(&bytes, 16) & 0x8000_0000, 0);
    assert_eq!(word(&bytes, 24), 3);
    assert_eq!(word(&bytes, 32), 24);
    // The second kind has its two names in order.
    let names = (word(&bytes, 28) & 0x7fff_ffff) as usize;
    assert_eq!(word(&bytes, names + 12), 2 << 16);
    assert_eq!((word(&bytes, names + 16), word(&bytes, names + 24)), (1, 2));
    // The address of the data is in the image, on a boundary of 4.
    let languages = (word(&bytes, names + 20) & 0x7fff_ffff) as usize;
    assert_eq!(word(&bytes, languages + 16), 1033);
    let data = word(&bytes, languages + 20) as usize;
    let place = word(&bytes, data);
    assert_eq!(place % 4, 0);
    assert_eq!(word(&bytes, data + 4), 3);
    let at = (place - 0x3000) as usize;
    assert_eq!(bytes[at..at + 3], [1, 2, 3]);
}

#[test]
fn two_resources_of_one_name_and_language_are_refused() {
    let one = Resource {
        kind: Id::Number(3),
        name: Id::Number(1),
        language: 0,
        bytes: vec![1],
    };
    let other = Resource {
        bytes: vec![2],
        ..one.clone()
    };
    assert_eq!(section(&[one.clone(), other.clone()], 0), None);
    let other = Resource {
        language: 1,
        ..other
    };
    assert!(section(&[one, other], 0).is_some());
}

/// Tables that point back at themselves hold no more than the file.
#[test]
fn a_table_of_tables_in_a_ring_ends() {
    let one = Resource {
        kind: Id::Number(3),
        name: Id::Number(1),
        language: 0,
        bytes: vec![1],
    };
    let mut bytes = edit(&image("a.dll"), Subsystem::Window, &[one]).unwrap();
    // The root says 65535 kinds and each points at the root.
    let root = 0x400;
    put(&mut bytes, root + 12, 0xffff_0000);
    put(&mut bytes, root + 20, 0x8000_0000);
    assert_eq!(read(&bytes), None);
}

/// Tables that many rows share count each time they are read.
#[test]
fn the_rows_of_all_the_tables_are_bounded() {
    let shared = |rows: u32| {
        let one = Resource {
            kind: Id::Number(3),
            name: Id::Number(1),
            language: 0,
            bytes: vec![0; 4000],
        };
        let mut bytes = edit(&image("a.dll"), Subsystem::Window, &[one]).unwrap();
        // Three tables of `rows` rows; every row points at the next table, the last at an empty record.
        let table = 16 + rows * 8;
        let at = |place: u32| 0x400 + place as usize;
        for level in 0..3 {
            put(&mut bytes, at(level * table + 12), rows << 16);
            let next = ((level + 1) * table) | if level < 2 { 0x8000_0000 } else { 0 };
            for row in 0..rows {
                put(&mut bytes, at(level * table + 16 + row * 8), row);
                put(&mut bytes, at(level * table + 20 + row * 8), next);
            }
        }
        read(&bytes).map(|found| found.len())
    };
    assert_eq!(shared(8), Some(512));
    assert_eq!(shared(64), None);
}

proptest! {
    #[test]
    fn what_is_written_is_read_back(
        resources in prop::collection::btree_map(
            (id(), id(), any::<u16>()),
            prop::collection::vec(any::<u8>(), 0..40),
            1..12,
        ),
    ) {
        let resources: Vec<Resource> = resources
            .into_iter()
            .map(|((kind, name, language), bytes)| Resource { kind, name, language, bytes })
            .collect();
        let edited = edit(&image("a.dll"), Subsystem::Window, &resources).unwrap();
        prop_assert_eq!(read(&edited).unwrap(), resources);
    }

    #[test]
    fn a_damaged_table_never_panics(
        one in resource(),
        two in resource(),
        edits in prop::collection::vec((0_usize..0x200, any::<u32>()), 1..6),
        cut in 0_usize..0x600,
    ) {
        if let Ok(mut bytes) = edit(&image("a.dll"), Subsystem::Window, &[one, two]) {
            let last = bytes.len() - 4;
            for (at, value) in edits {
                put(&mut bytes, (0x400 + at).min(last), value);
            }
            if let Some(found) = read(&bytes) {
                prop_assert!(found.iter().map(|r| r.bytes.len()).sum::<usize>() <= bytes.len());
            }
            let _ = read(&bytes[..cut.min(bytes.len())]);
        }
    }
}
