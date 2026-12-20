//! The reader of executables on a small image made here: both library tables, the time stamp,
//! and any damage or cut gives `None` or a result, never a panic.

use proptest::prelude::*;

use super::{read, Executable};

pub(crate) fn put(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

/// A PE32+ image (x64) with two libraries loaded at start and one on first use, in a second
/// section whose address differs from its place in the file.
pub(crate) fn image(first: &str) -> Vec<u8> {
    image_of(first, false)
}

/// The same image as PE32 (x86): machine 0x14c, optional header magic 0x10b, whose directories
/// begin 16 bytes earlier.
pub(crate) fn image32(first: &str) -> Vec<u8> {
    image_of(first, true)
}

fn image_of(first: &str, pe32: bool) -> Vec<u8> {
    let (machine, magic, size, directories) = if pe32 {
        (0x14c_u16, 0x10b_u16, 224, 96)
    } else {
        (0x8664, 0x20b, 240, 112)
    };
    let mut b = vec![0_u8; 0x400];
    b[..2].copy_from_slice(b"MZ");
    put(&mut b, 0x3c, 0x40);
    b[0x40..0x44].copy_from_slice(b"PE\0\0");
    b[0x44..0x46].copy_from_slice(&machine.to_le_bytes());
    b[0x46] = 2; // sections
    put(&mut b, 0x48, 0x1234_5678);
    b[0x54] = size; // size of the optional header
    let optional = 0x58;
    b[optional..optional + 2].copy_from_slice(&magic.to_le_bytes());
    put(&mut b, optional + 8, 0x100); // initialised data
    put(&mut b, optional + 32, 0x1000); // alignment of the sections in memory
    put(&mut b, optional + 36, 0x200); // and in the file
    put(&mut b, optional + 60, 0x200); // the headers
    put(&mut b, optional + 64, 0x77); // a checksum
    b[optional + 68] = 3; // a program of the console
    put(&mut b, optional + directories - 4, 16);
    put(&mut b, optional + directories + 8, 0x2000); // imports
    put(&mut b, optional + directories + 13 * 8, 0x2080); // delayed
    let sections = optional + usize::from(size);
    put(&mut b, sections + 12, 0x1000);
    put(&mut b, sections + 16, 0x10);
    put(&mut b, sections + 20, 0x3f0);
    put(&mut b, sections + 40 + 12, 0x2000);
    put(&mut b, sections + 40 + 16, 0x180);
    put(&mut b, sections + 40 + 20, 0x200);
    put(&mut b, 0x200 + 12, 0x2100);
    put(&mut b, 0x214 + 12, 0x2120);
    put(&mut b, 0x280 + 4, 0x2140);
    for (at, name) in [(0x300, first), (0x320, "KERNEL32.dll"), (0x340, "dxgi.dll")] {
        b[at..at + name.len()].copy_from_slice(name.as_bytes());
    }
    b
}

#[test]
fn the_libraries_and_the_time_stamp_are_read() {
    assert_eq!(
        read(&image("VCRUNTIME140.dll")),
        Some(Executable {
            libraries: vec![
                "VCRUNTIME140.dll".into(),
                "KERNEL32.dll".into(),
                "dxgi.dll".into()
            ],
            time_stamp: 0x1234_5678,
            subsystem: 3,
            checksum: 0x77,
            machine: 0x8664,
        })
    );
}

#[test]
fn a_pe32_image_is_read_as_a_pe32_plus_one() {
    let plus = read(&image("VCRUNTIME140.dll")).unwrap();
    assert_eq!(
        read(&image32("VCRUNTIME140.dll")),
        Some(Executable {
            machine: 0x14c,
            ..plus
        })
    );
    // A PE32 image read with the offsets of PE32+ would find no table at all.
    let mut bytes = image32("a.dll");
    put(&mut bytes, 0x58 + 92, 0);
    assert_eq!(read(&bytes).unwrap().libraries, Vec::<String>::new());
    // Another magic is no image.
    let mut bytes = image32("a.dll");
    bytes[0x58] = 0x0c;
    assert_eq!(read(&bytes), None);
}

#[test]
fn another_file_is_no_executable() {
    assert_eq!(read(b""), None);
    assert_eq!(read(b"MZ stand-in runner"), None);
    let whole = image("a.dll");
    for (at, value) in [(0, b'X'), (0x40, b'X'), (0x59, 0x03)] {
        let mut bytes = whole.clone();
        bytes[at] = value;
        assert_eq!(read(&bytes), None, "{at:#x}");
    }
    // An address outside every section, at and past the end of one.
    for rva in [0x2180, 0x1010, 0x9000, 0xffff_ffff] {
        let mut bytes = whole.clone();
        put(&mut bytes, 0x58 + 112 + 8, rva);
        assert_eq!(read(&bytes), None, "{rva:#x}");
    }
}

#[test]
fn an_image_without_the_tables_loads_nothing() {
    let mut bytes = image("a.dll");
    put(&mut bytes, 0x58 + 112 + 8, 0);
    put(&mut bytes, 0x58 + 112 + 13 * 8, 0);
    assert_eq!(read(&bytes).unwrap().libraries, Vec::<String>::new());
    let mut bytes = image("a.dll");
    put(&mut bytes, 0x58 + 108, 1);
    assert_eq!(read(&bytes).unwrap().libraries, Vec::<String>::new());
}

proptest! {
    #[test]
    fn a_damaged_or_cut_image_never_panics(
        cut in 0_usize..0x400,
        edits in prop::collection::vec((0_usize..0x400, any::<u32>()), 0..8),
    ) {
        let mut bytes = image("a.dll");
        for (at, value) in edits {
            let at = at.min(bytes.len() - 4);
            put(&mut bytes, at, value);
        }
        let _ = read(&bytes);
        let _ = read(&bytes[..cut]);
    }
}
