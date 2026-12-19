//! The editor of executables on the small image of the reader's tests: what it writes is read
//! back, the same every time, and any damage or cut is an error or a result, never a panic.

use proptest::prelude::*;

use super::{checksum, edit, Subsystem};
use crate::pe;
use crate::pe::tests::{image, image32, put};
use crate::pe_resources::{read, Id, Resource};

fn resource(kind: u16, name: u16, bytes: &[u8]) -> Resource {
    Resource {
        kind: Id::Number(kind),
        name: Id::Number(name),
        language: 1033,
        bytes: bytes.to_vec(),
    }
}

fn some() -> Vec<Resource> {
    vec![
        resource(3, 1, b"picture"),
        resource(16, 1, b"version"),
        resource(24, 1, b"manifest!"),
    ]
}

fn word(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

/// Where the optional header of the image begins.
const OPTIONAL: usize = 0x58;

#[test]
fn pe_edit_is_deterministic() {
    let whole = image("a.dll");
    let first = edit(&whole, Subsystem::Window, &some()).unwrap();
    assert_eq!(first, edit(&whole, Subsystem::Window, &some()).unwrap());
    // The order the resources are given in does not matter.
    let mut turned = some();
    turned.reverse();
    assert_eq!(first, edit(&whole, Subsystem::Window, &turned).unwrap());
    assert_eq!(read(&first).unwrap(), some());
    // What the image said before is still there.
    let (before, after) = (pe::read(&whole).unwrap(), pe::read(&first).unwrap());
    assert_eq!(after.libraries, before.libraries);
    assert_eq!(after.time_stamp, before.time_stamp);
    assert_eq!(first[0x200..0x400], whole[0x200..]);
}

#[test]
fn an_edit_writes_the_headers_windows_checks() {
    let edited = edit(&image("a.dll"), Subsystem::Window, &some()).unwrap();
    assert_eq!(edited[0x46], 3, "the number of sections");
    let header = OPTIONAL + 240 + 80;
    assert_eq!(&edited[header..header + 8], b".rsrc\0\0\0");
    let size = word(&edited, header + 8);
    assert_eq!(word(&edited, header + 12), 0x3000, "after the last section");
    let raw = word(&edited, header + 16);
    assert_eq!(raw, size.next_multiple_of(0x200));
    assert_eq!(word(&edited, header + 20), 0x400);
    assert_eq!(edited.len(), 0x400 + raw as usize);
    assert_eq!(word(&edited, header + 36), 0x4000_0040, "readable data");
    assert_eq!(word(&edited, OPTIONAL + 8), 0x100 + raw, "initialised data");
    assert_eq!(word(&edited, OPTIONAL + 56), 0x4000, "the image");
    assert_eq!(word(&edited, OPTIONAL + 112 + 16), 0x3000);
    assert_eq!(word(&edited, OPTIONAL + 112 + 20), size);
}

#[test]
fn an_edit_sets_the_subsystem() {
    for (subsystem, number) in [(Subsystem::Window, 2), (Subsystem::Console, 3)] {
        let edited = edit(&image("a.dll"), subsystem, &some()).unwrap();
        assert_eq!(edited[OPTIONAL + 68], number);
        assert_eq!(pe::read(&edited).unwrap().subsystem, u16::from(number));
    }
}

#[test]
fn an_edit_leaves_a_valid_checksum() {
    let edited = edit(&image("a.dll"), Subsystem::Window, &some()).unwrap();
    let written = word(&edited, OPTIONAL + 64);
    assert_ne!(written, 0);
    assert_eq!(checksum(&edited), Some(written));
    // The sum of every 16-bit word but the field, folded, and the size of the file.
    let mut sum: u64 = 0;
    for (i, pair) in edited.chunks(2).enumerate() {
        if i * 2 != OPTIONAL + 64 && i * 2 != OPTIONAL + 66 {
            sum += u64::from(pair[0]) | u64::from(pair[1]) << 8;
        }
    }
    while sum > 0xffff {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    assert_eq!(u64::from(written), sum + edited.len() as u64);
    // A byte changed later is seen, and an odd byte at the end counts.
    let mut changed = edited.clone();
    changed[0x250] ^= 1;
    assert_ne!(checksum(&changed), Some(written));
    let mut longer = edited;
    longer.push(1);
    assert_eq!(checksum(&longer), Some(written + 2));
}

#[test]
fn an_edit_keeps_the_resources_of_other_kinds() {
    let mut old = some();
    old.push(resource(10, 7, b"data"));
    old.push(Resource {
        kind: Id::Text(vec![0x41, 0x42]),
        name: Id::Text(vec![0x43]),
        language: 0,
        bytes: b"named".to_vec(),
    });
    let once = edit(&image("a.dll"), Subsystem::Console, &old).unwrap();
    let new = [resource(16, 1, b"newer"), resource(3, 9, b"other")];
    let twice = edit(&once, Subsystem::Window, &new).unwrap();
    let mut kept = vec![
        old[4].clone(),
        resource(3, 9, b"other"),
        resource(10, 7, b"data"),
        resource(16, 1, b"newer"),
        resource(24, 1, b"manifest!"),
    ];
    kept.sort();
    assert_eq!(read(&twice).unwrap(), kept);
}

#[test]
fn an_edit_drops_a_signature_and_keeps_data_after_the_sections() {
    let mut signed = image("a.dll");
    signed.extend_from_slice(&[7; 24]);
    let plain = edit(&image("a.dll"), Subsystem::Window, &some()).unwrap();
    // Data after the sections stays where it is.
    let edited = edit(&signed, Subsystem::Window, &some()).unwrap();
    assert_eq!(edited[0x400..0x418], [7; 24]);
    assert_eq!(word(&edited, OPTIONAL + 240 + 80 + 20), 0x600);
    assert_eq!(read(&edited).unwrap(), some());
    // The same bytes as a signature go, with their directory.
    put(&mut signed, OPTIONAL + 112 + 32, 0x400);
    put(&mut signed, OPTIONAL + 112 + 36, 24);
    assert_eq!(edit(&signed, Subsystem::Window, &some()).unwrap(), plain);
    // A signature that is not the end of the file is no signature.
    put(&mut signed, OPTIONAL + 112 + 36, 16);
    assert!(edit(&signed, Subsystem::Window, &some()).is_err());
    put(&mut signed, OPTIONAL + 112 + 32, 0x300);
    put(&mut signed, OPTIONAL + 112 + 36, 0x118);
    assert!(edit(&signed, Subsystem::Window, &some()).is_err());
}

#[test]
fn truncated_pe_is_a_coded_error() {
    let whole = image("a.dll");
    for cut in 0..whole.len() {
        let error = edit(&whole[..cut], Subsystem::Window, &some()).unwrap_err();
        assert_eq!(
            error.code().to_string(),
            "ATL-EXPORT-0013",
            "{cut:#x}: {error}"
        );
    }
    let edited = edit(&whole, Subsystem::Window, &some()).unwrap();
    for cut in 0..edited.len() {
        assert!(
            edit(&edited[..cut], Subsystem::Window, &some()).is_err(),
            "{cut:#x}"
        );
    }
}

#[test]
fn an_executable_that_cannot_take_a_section_is_refused() {
    let whole = image("a.dll");
    let set = |at: usize, value: u32| {
        let mut bytes = whole.clone();
        put(&mut bytes, at, value);
        bytes
    };
    for (bytes, why) in [
        (b"MZ stand-in runner".to_vec(), "PE32+"),
        (set(OPTIONAL + 60, 0x1bf), "no room"),
        (set(OPTIONAL + 240 + 80 + 4, 1), "no room"),
        (set(OPTIONAL + 240 + 20, 0x1bf), "no room"),
        (set(OPTIONAL + 108, 4), "directories"),
        (set(OPTIONAL + 108, 17), "directories"),
        (set(OPTIONAL + 32, 0), "alignment"),
        (set(OPTIONAL + 32, 0x1001), "alignment"),
        (set(OPTIONAL + 36, 3), "alignment"),
        (set(OPTIONAL + 36, 0x8000_0000), "alignment"),
        (set(OPTIONAL + 240 + 40 + 8, 0xffff_f000), "too large"),
        (set(OPTIONAL + 112 + 16, 0x9000), "resources"),
    ] {
        let error = edit(&bytes, Subsystem::Window, &some()).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-EXPORT-0013", "{error}");
        assert!(error.to_string().contains(why), "{why}: {error}");
    }
    // The room is enough to the byte.
    assert!(edit(&set(OPTIONAL + 60, 0x1c0), Subsystem::Window, &some()).is_ok());
}

/// An x86 executable (PE32) is read and stamped as an x64 one: only the place of its directories
/// differs, and the new section is the same bytes.
#[test]
fn a_pe32_image_is_read_and_edited() {
    let whole = image32("a.dll");
    let before = pe::read(&whole).unwrap();
    assert_eq!(before.machine, 0x14c);
    assert_eq!(
        before.libraries,
        pe::read(&image("a.dll")).unwrap().libraries
    );
    let edited = edit(&whole, Subsystem::Window, &some()).unwrap();
    assert_eq!(edited, edit(&whole, Subsystem::Window, &some()).unwrap());
    assert_eq!(read(&edited).unwrap(), some());
    let after = pe::read(&edited).unwrap();
    assert_eq!(after.machine, 0x14c);
    assert_eq!(after.libraries, before.libraries);
    assert_eq!(after.time_stamp, before.time_stamp);
    assert_eq!(after.subsystem, 2);
    assert_eq!(checksum(&edited), Some(after.checksum));
    assert_eq!(u16::from_le_bytes([edited[0x58], edited[0x59]]), 0x10b);
    let header = OPTIONAL + 224 + 80;
    assert_eq!(&edited[header..header + 8], b".rsrc\0\0\0");
    let size = word(&edited, header + 8);
    assert_eq!(word(&edited, header + 12), 0x3000);
    assert_eq!(
        word(&edited, OPTIONAL + 96 + 16),
        0x3000,
        "PE32's directory"
    );
    assert_eq!(word(&edited, OPTIONAL + 96 + 20), size);
    assert_eq!(word(&edited, OPTIONAL + 112 + 16), 0, "not PE32+'s place");
    let plus = edit(&image("a.dll"), Subsystem::Window, &some()).unwrap();
    assert_eq!(edited[0x200..], plus[0x200..]);
    // A signature of PE32 goes as one of PE32+ does.
    let mut signed = whole.clone();
    signed.extend_from_slice(&[7; 24]);
    put(&mut signed, OPTIONAL + 96 + 32, 0x400);
    put(&mut signed, OPTIONAL + 96 + 36, 24);
    assert_eq!(edit(&signed, Subsystem::Window, &some()).unwrap(), edited);
}

/// Windows loads 96 sections at most.
#[test]
fn the_ninety_sixth_section_is_the_last() {
    let with = |sections: u8| {
        let mut bytes = image("a.dll");
        bytes.truncate(OPTIONAL + 240);
        bytes.resize(0x1200, 0);
        put(&mut bytes, OPTIONAL + 60, 0x1200);
        bytes[0x46] = sections;
        edit(&bytes, Subsystem::Window, &some())
    };
    assert!(with(95).is_ok());
    let error = with(96).unwrap_err().to_string();
    assert!(error.contains("no room"), "{error}");
}

proptest! {
    #[test]
    fn a_damaged_or_cut_image_is_edited_or_refused(
        cut in 0_usize..0x400,
        edits in prop::collection::vec((0_usize..0x400, any::<u32>()), 0..8),
        again in prop::collection::vec((0_usize..0x600, any::<u32>()), 0..8),
    ) {
        let mut bytes = image("a.dll");
        for (at, value) in edits {
            put(&mut bytes, at.min(0x3fc), value);
        }
        let _ = edit(&bytes, Subsystem::Window, &some());
        let _ = edit(&bytes[..cut], Subsystem::Window, &some());
        let mut bytes = edit(&image("a.dll"), Subsystem::Window, &some()).unwrap();
        let last = bytes.len() - 4;
        for (at, value) in again {
            put(&mut bytes, at.min(last), value);
        }
        let _ = edit(&bytes, Subsystem::Window, &some());
        let _ = checksum(&bytes[..cut]);
    }
}
