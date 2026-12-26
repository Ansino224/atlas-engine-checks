//! Tests of the save slots: the size ceiling, the three generations, recovery from a damaged
//! newest file, the slot list, deletion and slot names.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use crate::container::{SaveFile, MAX_HEADER, PREFIX};
use crate::slots::{check_slot_name, head_bytes, SaveSlots, DEFAULT_MAX_SIZE, GENERATIONS};

static NEXT: AtomicU32 = AtomicU32::new(0);

/// A temporary folder removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("atlas-save-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&self.0)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn save(slot: &str, marker: u8) -> SaveFile {
    let mut file = SaveFile::new("demo", slot).with_tick(u64::from(marker));
    file.add_section("world", vec![marker; 32]);
    file
}

fn code(error: &atlas_core::AtlasError) -> String {
    error.code().to_string()
}

#[test]
fn size_ceiling_is_a_coded_error_not_a_broken_save() {
    let dir = Scratch::new();
    let slots = SaveSlots::new(dir.path(), "demo").with_max_size(200);
    slots.write(&save("one", 1)).unwrap();
    let mut big = save("one", 2);
    big.add_section("world", vec![2; 400]);
    let error = slots.write(&big).unwrap_err();
    assert_eq!(code(&error), "ATL-SAVE-0005");
    assert!(error.to_string().contains("200"), "{error}");
    // The good save is untouched and no other file was made.
    assert_eq!(slots.read("one").unwrap().file, save("one", 1));
    assert_eq!(dir.names(), ["one.atlsave"]);
    assert_eq!(DEFAULT_MAX_SIZE, 64 << 20);
    assert_eq!(
        SaveSlots::new(dir.path(), "demo").max_size(),
        DEFAULT_MAX_SIZE
    );
}

#[test]
fn three_generations_are_kept() {
    let dir = Scratch::new();
    let slots = SaveSlots::new(dir.path(), "demo");
    assert_eq!(GENERATIONS, 3);
    for marker in 1..=5 {
        slots.write(&save("run", marker)).unwrap();
    }
    assert_eq!(
        dir.names(),
        ["run.atlsave", "run.atlsave.1", "run.atlsave.2"]
    );
    for (generation, marker) in [(0, 5_u8), (1, 4), (2, 3)] {
        let path = slots.path_of("run", generation).unwrap();
        let bytes = std::fs::read(path).unwrap();
        let file = SaveFile::decode("run", &bytes, DEFAULT_MAX_SIZE).unwrap();
        assert_eq!(file.tick, u64::from(marker), "generation {generation}");
    }
    let loaded = slots.read("run").unwrap();
    assert_eq!((loaded.generation, loaded.file.tick), (0, 5));
    assert!(loaded.skipped.is_empty());
}

#[test]
fn a_damaged_newest_file_falls_back_to_the_previous_generation() {
    let dir = Scratch::new();
    let slots = SaveSlots::new(dir.path(), "demo");
    slots.write(&save("run", 1)).unwrap();
    slots.write(&save("run", 2)).unwrap();
    let main = slots.path_of("run", 0).unwrap();
    let mut bytes = std::fs::read(&main).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 0xff;
    std::fs::write(&main, &bytes).unwrap();
    let loaded = slots.read("run").unwrap();
    assert_eq!((loaded.generation, loaded.file.tick), (1, 1));
    assert_eq!(loaded.skipped.len(), 1);
    assert_eq!(code(&loaded.skipped[0]), "ATL-SAVE-0003");
    // Every generation damaged: the error of the newest one.
    let first = slots.path_of("run", 1).unwrap();
    std::fs::write(first, b"garbage").unwrap();
    let error = slots.read("run").unwrap_err();
    assert_eq!(code(&error), "ATL-SAVE-0003");
}

#[test]
fn a_save_of_another_game_is_refused() {
    let dir = Scratch::new();
    SaveSlots::new(dir.path(), "other")
        .write(&SaveFile::new("other", "one"))
        .unwrap();
    let error = SaveSlots::new(dir.path(), "demo").read("one").unwrap_err();
    assert_eq!(code(&error), "ATL-SAVE-0009");
    assert!(error.to_string().contains("other"), "{error}");
    // A file made for another slot name in this slot is refused the same way it was written.
    let error = SaveSlots::new(dir.path(), "demo")
        .write(&SaveFile::new("other", "two"))
        .unwrap_err();
    assert_eq!(code(&error), "ATL-SAVE-0009");
}

#[test]
fn slots_are_listed_from_their_headers_and_deleted_with_every_generation() {
    let dir = Scratch::new();
    let slots = SaveSlots::new(dir.path(), "demo");
    assert!(slots.list().unwrap().is_empty(), "no folder yet: no slot");
    slots.write(&save("b", 1)).unwrap();
    slots.write(&save("b", 2)).unwrap();
    slots.write(&save("a", 3)).unwrap();
    std::fs::write(dir.path().join("notes.txt"), "not a save").unwrap();
    let list = slots.list().unwrap();
    let seen: Vec<(&str, Option<u64>)> = list
        .iter()
        .map(|s| (s.slot.as_str(), s.header.as_ref().map(|h| h.tick)))
        .collect();
    assert_eq!(seen, [("a", Some(3)), ("b", Some(2))]);
    assert!(slots.exists("a") && !slots.exists("c"));
    assert!(slots.delete("b").unwrap());
    assert!(!slots.delete("b").unwrap(), "nothing left to delete");
    assert_eq!(dir.names(), ["a.atlsave", "notes.txt"]);
    let error = slots.read("b").unwrap_err();
    assert_eq!(code(&error), "ATL-SAVE-0007");
}

#[test]
fn slot_names_are_short_lowercase_words() {
    for good in ["a", "slot_1", "auto-3", "x2345678901234567890123456789012"] {
        check_slot_name(good).unwrap();
    }
    for bad in [
        "",
        "A",
        "../up",
        "a b",
        "a.b",
        "x23456789012345678901234567890123",
        "é", // lang-ignore
    ] {
        let error = check_slot_name(bad).unwrap_err();
        assert_eq!(code(&error), "ATL-SAVE-0006", "{bad}");
    }
    let dir = Scratch::new();
    let slots = SaveSlots::new(dir.path(), "demo");
    assert_eq!(code(&slots.read("../x").unwrap_err()), "ATL-SAVE-0006");
    assert_eq!(
        code(&slots.write(&save("No", 1)).unwrap_err()),
        "ATL-SAVE-0006"
    );
    assert_eq!(code(&slots.delete("..").unwrap_err()), "ATL-SAVE-0006");
}

#[test]
fn a_write_whose_staging_file_was_left_by_a_crash_still_loads_the_newest() {
    // A crash between the rotation and the last rename leaves the verified new file under its
    // staging name and no main file: the loader takes it before the older generations.
    let dir = Scratch::new();
    let slots = SaveSlots::new(dir.path(), "demo");
    slots.write(&save("run", 1)).unwrap();
    slots.write(&save("run", 2)).unwrap();
    let main = slots.path_of("run", 0).unwrap();
    let staging = dir.path().join("run.atlsave.new");
    std::fs::rename(&main, &staging).unwrap();
    let loaded = slots.read("run").unwrap();
    assert_eq!(loaded.file.tick, 2);
    assert!(slots.exists("run"));
    // The next write cleans the staging name up.
    slots.write(&save("run", 3)).unwrap();
    assert_eq!(
        dir.names(),
        ["run.atlsave", "run.atlsave.1", "run.atlsave.2"]
    );
}

#[test]
fn the_ceiling_of_a_read_and_the_names_a_list_knows() {
    let dir = Scratch::new();
    let slots = SaveSlots::new(dir.path(), "demo");
    assert_eq!(slots.game(), "demo");
    slots.write(&save("one", 1)).unwrap();
    let size = std::fs::metadata(slots.path_of("one", 0).unwrap())
        .unwrap()
        .len();
    let exact = SaveSlots::new(dir.path(), "demo").with_max_size(size);
    assert_eq!(
        exact.read("one").unwrap().file.tick,
        1,
        "the ceiling itself reads"
    );
    let below = SaveSlots::new(dir.path(), "demo").with_max_size(size - 1);
    assert_eq!(code(&below.read("one").unwrap_err()), "ATL-SAVE-0005");
    // Slots known only by a staging file or an older generation are listed; other names are not.
    for name in [
        "s.atlsave.new",
        "g.atlsave.2",
        "x.atlsave.7",
        "y.atlsave.old",
        "Bad.atlsave",
    ] {
        std::fs::write(dir.path().join(name), b"x").unwrap();
    }
    let names: Vec<String> = slots.list().unwrap().into_iter().map(|s| s.slot).collect();
    assert_eq!(names, ["g", "one", "s"]);
}

#[test]
fn a_copy_of_a_slot_reads_in_another_folder_as_the_slot_does() {
    let (here, there) = (Scratch::new(), Scratch::new());
    let slots = SaveSlots::new(here.path(), "demo");
    let other = SaveSlots::new(there.path(), "demo");
    assert_eq!(slots.copy("one").unwrap(), None, "no file");
    assert_eq!(code(&slots.copy("../one").unwrap_err()), "ATL-SAVE-0006");
    assert_eq!(
        code(&other.put("../one", b"x").unwrap_err()),
        "ATL-SAVE-0006"
    );
    slots.write(&save("one", 1)).unwrap();
    slots.write(&save("one", 2)).unwrap();
    let newest = slots.path_of("one", 0).unwrap();
    let good = std::fs::read(&newest).unwrap();
    assert_eq!(slots.copy("one").unwrap(), Some(good.clone()));
    // A damaged newest file: the copy is the generation a load takes.
    let mut damaged = good.clone();
    *damaged.last_mut().unwrap() ^= 0xff;
    std::fs::write(&newest, &damaged).unwrap();
    let copy = slots.copy("one").unwrap().unwrap();
    other.write(&save("one", 8)).unwrap();
    other.write(&save("one", 9)).unwrap();
    other.put("one", &copy).unwrap();
    assert_eq!(there.names(), ["one.atlsave"], "the only file of the slot");
    let read = slots.read("one").unwrap();
    assert_eq!(read.generation, 1);
    assert_eq!(other.read("one").unwrap().file, read.file);
    // Nothing that reads: the copy fails with the same error.
    std::fs::write(slots.path_of("one", 1).unwrap(), &damaged[..40]).unwrap();
    assert_eq!(slots.copy("one").unwrap(), Some(damaged));
    other
        .put("one", &slots.copy("one").unwrap().unwrap())
        .unwrap();
    let errors = [&slots, &other].map(|s| s.read("one").unwrap_err().to_string());
    assert_eq!(errors[0], errors[1]);
}

#[test]
fn a_copy_stops_one_byte_after_the_ceiling() {
    let dir = Scratch::new();
    let slots = SaveSlots::new(dir.path(), "demo").with_max_size(50);
    slots.put("big", &[7; 90]).unwrap();
    assert_eq!(slots.copy("big").unwrap(), Some(vec![7; 51]));
    assert_eq!(code(&slots.read("big").unwrap_err()), "ATL-SAVE-0005");
    slots.put("big", &[7; 51]).unwrap();
    assert_eq!(code(&slots.read("big").unwrap_err()), "ATL-SAVE-0005");
}

/// The slots of the game `demo` with the id `id` in `dir`.
fn of_id(dir: &Path, id: &str) -> SaveSlots {
    SaveSlots::new(dir, "demo").with_id(id)
}

/// RR-26: the name is the same, the game is not.
#[test]
fn a_save_of_another_id_is_refused_and_never_overwritten() {
    let dir = Scratch::new();
    let (ours, theirs) = (of_id(dir.path(), "demo-1"), of_id(dir.path(), "demo-2"));
    for marker in 1..=3 {
        theirs
            .write(&save("one", marker).with_id("demo-2"))
            .unwrap();
    }
    let before: Vec<Vec<u8>> = (0..GENERATIONS)
        .map(|g| std::fs::read(theirs.path_of("one", g).unwrap()).unwrap())
        .collect();
    let refused = |error: atlas_core::AtlasError| {
        assert_eq!(code(&error), "ATL-SAVE-0009");
        let text = error.to_string();
        assert!(text.contains("demo-1") && text.contains("demo-2"), "{text}");
    };
    refused(ours.write(&save("one", 9).with_id("demo-1")).unwrap_err());
    refused(ours.read("one").unwrap_err());
    // A game without an id does not take it either.
    let plain = SaveSlots::new(dir.path(), "demo");
    assert_eq!(
        code(&plain.write(&save("one", 9)).unwrap_err()),
        "ATL-SAVE-0009"
    );
    // Nor when only an older file is of the other game.
    std::fs::remove_file(theirs.path_of("one", 0).unwrap()).unwrap();
    refused(ours.write(&save("one", 9).with_id("demo-1")).unwrap_err());
    for (g, bytes) in before.iter().enumerate().skip(1) {
        let now = std::fs::read(theirs.path_of("one", g).unwrap()).unwrap();
        assert_eq!(&now, bytes, "generation {g}");
    }
    assert_eq!(ours.list().unwrap()[0].header, None);
    // A slot of its own beside it works.
    ours.write(&save("two", 4).with_id("demo-1")).unwrap();
    assert_eq!(ours.read("two").unwrap().file.tick, 4);
}

/// A damaged file is nobody's: the slot is written again, as before.
#[test]
fn a_damaged_file_does_not_block_its_slot() {
    let dir = Scratch::new();
    let slots = of_id(dir.path(), "demo-1");
    slots.write(&save("one", 1).with_id("demo-1")).unwrap();
    std::fs::write(slots.path_of("one", 0).unwrap(), b"garbage").unwrap();
    slots.write(&save("one", 2).with_id("demo-1")).unwrap();
    assert_eq!(slots.read("one").unwrap().file.tick, 2);
}

/// RR-26: a renamed game reads what it saved under its id, and the saves of its old name.
#[test]
fn an_id_outlives_the_name() {
    let dir = Scratch::new();
    of_id(dir.path(), "demo-1")
        .write(&save("one", 1).with_id("demo-1"))
        .unwrap();
    SaveSlots::new(dir.path(), "demo")
        .write(&save("two", 2))
        .unwrap();
    let renamed = SaveSlots::new(dir.path(), "new").with_id("demo-1");
    assert_eq!(renamed.read("one").unwrap().file.tick, 1);
    assert_eq!(code(&renamed.read("two").unwrap_err()), "ATL-SAVE-0009");
    let renamed = renamed.with_old_name("demo");
    assert_eq!(renamed.read("two").unwrap().file.tick, 2);
}

/// RR-26: a project that gains an id finds its old saves; the old folder is only read.
#[test]
fn the_saves_of_the_old_folder_are_copied_once() {
    let (old, new) = (Scratch::new(), Scratch::new());
    let before = SaveSlots::new(old.path(), "demo");
    for marker in 1..=3 {
        before.write(&save("one", marker)).unwrap();
    }
    before.write(&save("two", 7)).unwrap();
    SaveSlots::new(old.path(), "other")
        .write(&SaveFile::new("other", "three"))
        .unwrap();
    let there = old.names();
    let slots = SaveSlots::new(new.path(), "demo")
        .with_id("demo-1")
        .with_old_name("demo");
    // One saved since the game has its id is newer: it stays.
    slots.write(&save("two", 8).with_id("demo-1")).unwrap();
    assert_eq!(slots.adopt(old.path()).unwrap(), 1);
    assert_eq!(slots.read("one").unwrap().file.tick, 3);
    let older = slots.path_of("one", 2).unwrap();
    assert!(older.is_file(), "with its older generations");
    assert_eq!(slots.read("two").unwrap().file.tick, 8);
    assert!(!slots.exists("three"), "of another game");
    // A slot the person deletes does not come back.
    assert!(slots.delete("one").unwrap());
    assert_eq!(slots.adopt(old.path()).unwrap(), 0);
    assert!(!slots.exists("one"));
    assert_eq!(old.names(), there);
    assert_eq!(before.read("one").unwrap().file.tick, 3);
}

#[test]
fn a_copy_that_was_cut_goes_on_at_the_next_start() {
    let (old, new) = (Scratch::new(), Scratch::new());
    let before = SaveSlots::new(old.path(), "demo");
    before.write(&save("one", 1)).unwrap();
    before.write(&save("one", 2)).unwrap();
    // The older file was copied, the game ended before the current one.
    std::fs::create_dir_all(new.path()).unwrap();
    std::fs::copy(
        before.path_of("one", 1).unwrap(),
        new.path().join("one.atlsave.1"),
    )
    .unwrap();
    let slots = of_id(new.path(), "demo-1");
    assert_eq!(slots.adopt(old.path()).unwrap(), 1);
    assert_eq!(slots.read("one").unwrap().file.tick, 2);
    // Nothing to take makes nothing.
    let (none, empty) = (Scratch::new(), Scratch::new());
    let slots = of_id(none.path(), "demo-1");
    assert_eq!(slots.adopt(empty.path()).unwrap(), 0);
    std::fs::create_dir_all(empty.path()).unwrap();
    assert_eq!(slots.adopt(empty.path()).unwrap(), 0);
    assert!(!none.path().exists());
}

#[test]
fn a_header_that_states_a_huge_length_is_read_up_to_its_bound() {
    // A file with no end: every byte states a header of 4 GB.
    let head = head_bytes(std::io::repeat(0xff)).unwrap();
    assert_eq!(head.len(), PREFIX + MAX_HEADER + 1);
    // An honest one is read to its own length.
    let mut bytes = save("one", 1).encode(DEFAULT_MAX_SIZE).unwrap();
    let length = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]);
    bytes.extend([7; 64]);
    let head = head_bytes(bytes.as_slice()).unwrap();
    assert_eq!(head, bytes[..PREFIX + length as usize]);
    assert!(head_bytes(&bytes[..15]).is_none());
}
