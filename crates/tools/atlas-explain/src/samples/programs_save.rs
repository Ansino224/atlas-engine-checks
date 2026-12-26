//! Sample programs, group save: domain SAVE (the save container, slots and world of
//! `atlas-save`). The table is in `samples.rs`.

// Clippy accepts a wildcard of `super` when the crate is built for tests, so the expectation holds only otherwise.
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the programs share the imports and helpers of the table file"
    )
)]
use super::*;

use atlas_save::{check_slot_name, restore_world, SaveFile, SaveSlots, DEFAULT_MAX_SIZE};

pub(super) fn save_0001() -> AtlasError {
    SaveFile::decode("notes.txt", b"just some text", DEFAULT_MAX_SIZE)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn save_0002() -> AtlasError {
    let run = || -> Result<SaveFile> {
        let mut save = SaveFile::new("demo", "one");
        save.add_section("world", vec![7; 100]);
        let bytes = save.encode(DEFAULT_MAX_SIZE)?;
        // The copy stopped 40 bytes before the end.
        SaveFile::decode("one", &bytes[..bytes.len() - 40], DEFAULT_MAX_SIZE)
    };
    run().err().unwrap_or_else(unexpected)
}

pub(super) fn save_0003() -> AtlasError {
    let run = || -> Result<SaveFile> {
        let mut save = SaveFile::new("demo", "one");
        save.add_section("world", vec![7; 100]);
        let mut bytes = save.encode(DEFAULT_MAX_SIZE)?;
        // One byte of the world changed after the file was written.
        let last = bytes.len() - 1;
        bytes[last] ^= 0xff;
        SaveFile::decode("one", &bytes, DEFAULT_MAX_SIZE)
    };
    run().err().unwrap_or_else(unexpected)
}

pub(super) fn save_0004() -> AtlasError {
    let run = || -> Result<SaveFile> {
        let mut bytes = SaveFile::new("demo", "one").encode(DEFAULT_MAX_SIZE)?;
        // A save written by a later build, with container version 9.
        bytes[8..12].copy_from_slice(&9_u32.to_le_bytes());
        SaveFile::decode("one", &bytes, DEFAULT_MAX_SIZE)
    };
    run().err().unwrap_or_else(unexpected)
}

pub(super) fn save_0005() -> AtlasError {
    let mut save = SaveFile::new("demo", "one");
    save.add_section("world", vec![7; 4096]);
    // A game that keeps its saves under 1 KiB.
    save.encode(1024).err().unwrap_or_else(unexpected)
}

pub(super) fn save_0006() -> AtlasError {
    check_slot_name("My Slot").err().unwrap_or_else(unexpected)
}

pub(super) fn save_0007() -> AtlasError {
    let slots = SaveSlots::new(std::env::temp_dir().join("atlas-explain-no-saves"), "demo");
    slots.read("empty").err().unwrap_or_else(unexpected)
}

pub(super) fn save_0009() -> AtlasError {
    let slots = SaveSlots::new(std::env::temp_dir().join("atlas-explain-no-saves"), "demo");
    // A save made by another game, put in this game's slot.
    let foreign = SaveFile::new("other", "one");
    slots.write(&foreign).err().unwrap_or_else(unexpected)
}

pub(super) fn save_0010() -> AtlasError {
    // A world section that holds only a null value.
    restore_world("one", &[0], &TypeRegistry::new(), &[])
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn save_0018() -> AtlasError {
    let mut save = SaveFile::new("demo", "one");
    for room in 0..300 {
        // One section for all the rooms would do.
        save.add_section(&format!("room{room}"), vec![7; 4]);
    }
    save.encode(DEFAULT_MAX_SIZE)
        .err()
        .unwrap_or_else(unexpected)
}
