//! Tests of the save container: the round trip, the coded errors of a damaged, truncated,
//! foreign or newer file, the migration chain, and a fuzz-lite pass over the reader.

use atlas_math::Pcg32;

use crate::container::{decode_with, SaveFile, SaveMigrations, MAGIC, SAVE_VERSION};

const BIG: u64 = 1 << 20;

fn sample() -> SaveFile {
    let mut file = SaveFile::new("demo", "slot1")
        .with_time(1_700_000_000)
        .with_tick(42);
    file.add_section("world", b"world bytes".to_vec());
    file.add_section("game", vec![1, 2, 3, 0, 255]);
    file
}

fn code(error: &atlas_core::AtlasError) -> String {
    error.code().to_string()
}

#[test]
fn save_container_round_trips() {
    let file = sample();
    let bytes = file.encode(BIG).unwrap();
    assert_eq!(&bytes[..8], &MAGIC);
    let back = SaveFile::decode("slot1.atlsave", &bytes, BIG).unwrap();
    assert_eq!(back, file);
    assert_eq!(back.section("world"), Some(&b"world bytes"[..]));
    assert_eq!(back.section("game"), Some(&[1, 2, 3, 0, 255][..]));
    assert_eq!(back.section("none"), None);
    assert_eq!((back.game.as_str(), back.slot.as_str()), ("demo", "slot1"));
    assert_eq!(
        (back.time, back.tick, back.version),
        (1_700_000_000, 42, SAVE_VERSION)
    );
    assert_eq!(back.engine, env!("CARGO_PKG_VERSION"));
    // The same file always gives the same bytes.
    assert_eq!(back.encode(BIG).unwrap(), bytes);
    // The header alone names every section with its length and hash.
    let header = SaveFile::decode_header("slot1.atlsave", &bytes, BIG).unwrap();
    let names: Vec<(&str, u64)> = header
        .sections
        .iter()
        .map(|s| (s.name.as_str(), s.length))
        .collect();
    assert_eq!(names, [("world", 11), ("game", 5)]);
    assert_eq!(header.sections[0].hash, atlas_math::fnv1a64(b"world bytes"));
    assert_eq!((header.game.as_str(), header.tick), ("demo", 42));
}

#[test]
fn a_section_added_twice_keeps_the_last_bytes() {
    let mut file = SaveFile::new("demo", "a");
    file.add_section("world", vec![1]);
    file.add_section("world", vec![2, 2]);
    assert_eq!(file.section("world"), Some(&[2, 2][..]));
    assert_eq!(file.header().sections.len(), 1);
}

#[test]
fn damaged_and_truncated_saves_are_coded_errors() {
    let bytes = sample().encode(BIG).unwrap();
    // Cut at every byte offset: always a coded error, never a panic or a wrong file.
    for cut in 0..bytes.len() {
        let error = SaveFile::decode("s", &bytes[..cut], BIG).unwrap_err();
        assert_eq!(code(&error), "ATL-SAVE-0002", "cut at {cut}: {error}");
    }
    // One flipped bit in each part names the part.
    let header_end = bytes.len() - 16;
    let mut header = bytes.clone();
    header[30] ^= 0x10;
    let error = SaveFile::decode("s", &header, BIG).unwrap_err();
    assert_eq!(code(&error), "ATL-SAVE-0003");
    assert!(error.to_string().contains("header"), "{error}");
    let mut world = bytes.clone();
    world[header_end] ^= 0x01;
    let error = SaveFile::decode("s", &world, BIG).unwrap_err();
    assert_eq!(code(&error), "ATL-SAVE-0003");
    assert!(error.to_string().contains("`world`"), "{error}");
    let mut game = bytes.clone();
    let last = game.len() - 1;
    game[last] ^= 0x80;
    let error = SaveFile::decode("s", &game, BIG).unwrap_err();
    assert!(error.to_string().contains("`game`"), "{error}");
    // Bytes after the last section.
    let mut longer = bytes.clone();
    longer.extend_from_slice(&[0, 0]);
    let error = SaveFile::decode("s", &longer, BIG).unwrap_err();
    assert_eq!(code(&error), "ATL-SAVE-0003");
    assert!(error.to_string().contains(" 2 byte(s) follow"), "{error}");
    // A prefix with an empty header is whole but unreadable.
    let mut empty = MAGIC.to_vec();
    empty.extend_from_slice(&SAVE_VERSION.to_le_bytes());
    empty.extend_from_slice(&0_u32.to_le_bytes());
    empty.extend_from_slice(&atlas_math::fnv1a64(&[]).to_le_bytes());
    let error = SaveFile::decode("s", &empty, BIG).unwrap_err();
    assert_eq!(code(&error), "ATL-SAVE-0003", "{error}");
    // A file that is not a save at all.
    let error = SaveFile::decode("notes.txt", b"hello, this is text", BIG).unwrap_err();
    assert_eq!(code(&error), "ATL-SAVE-0001");
    assert!(error.to_string().contains("notes.txt"), "{error}");
    // A save of a newer build: refused, naming both versions.
    let mut newer = bytes.clone();
    newer[8..12].copy_from_slice(&(SAVE_VERSION + 1).to_le_bytes());
    let error = SaveFile::decode("s", &newer, BIG).unwrap_err();
    assert_eq!(code(&error), "ATL-SAVE-0004");
    assert!(error.to_string().contains(&(SAVE_VERSION + 1).to_string()));
    // Version 0 was never written.
    let mut zero = bytes;
    zero[8..12].copy_from_slice(&0_u32.to_le_bytes());
    assert_eq!(
        code(&SaveFile::decode("s", &zero, BIG).unwrap_err()),
        "ATL-SAVE-0004"
    );
}

#[test]
fn the_reader_refuses_a_file_above_the_ceiling_before_reading_it() {
    let bytes = sample().encode(BIG).unwrap();
    let limit = (bytes.len() - 1) as u64;
    let error = SaveFile::decode("s", &bytes, limit).unwrap_err();
    assert_eq!(code(&error), "ATL-SAVE-0005");
    let error = sample().encode(limit).unwrap_err();
    assert_eq!(code(&error), "ATL-SAVE-0005");
    assert!(error.to_string().contains(&limit.to_string()), "{error}");
    assert!(
        sample().encode(bytes.len() as u64).is_ok(),
        "the ceiling itself fits"
    );
}

#[expect(clippy::unnecessary_wraps, reason = "an upgrade step returns a result")]
fn bump(file: &mut SaveFile) -> atlas_core::Result<()> {
    let mut world = file.section("world").unwrap_or_default().to_vec();
    world.extend_from_slice(b" v2");
    file.add_section("world", world);
    Ok(())
}

#[test]
fn an_older_save_goes_through_the_migration_chain() {
    let bytes = sample().encode(BIG).unwrap();
    let mut chain = SaveMigrations::new(SAVE_VERSION + 1);
    chain.add(SAVE_VERSION, bump).unwrap();
    let (file, migrated) = decode_with("s", &bytes, BIG, &chain).unwrap();
    assert!(migrated);
    assert_eq!(file.version, SAVE_VERSION + 1);
    assert_eq!(file.section("world"), Some(&b"world bytes v2"[..]));
    // A chain with a missing step cannot upgrade: the file is refused as too old.
    let gap = SaveMigrations::new(SAVE_VERSION + 2);
    let error = decode_with("s", &bytes, BIG, &gap).unwrap_err();
    assert_eq!(code(&error), "ATL-SAVE-0004");
    // A step registered twice, or not below the current version, is a usage error.
    assert!(chain.add(SAVE_VERSION, bump).is_err());
    assert!(chain.add(SAVE_VERSION + 1, bump).is_err());
    assert!(chain.add(0, bump).is_err(), "no version below the oldest");
    // The engine's own chain reads the current version as it is.
    let (same, migrated) = decode_with("s", &bytes, BIG, &SaveMigrations::engine()).unwrap();
    assert!(!migrated);
    assert_eq!(same, sample());
}

/// Fuzz-lite: random damage (flips, cuts, insertions, random files) never panics, never
/// allocates past the ceiling, and either reads a valid file or gives a SAVE code.
#[test]
fn save_reader_survives_random_damage() {
    let bytes = sample().encode(BIG).unwrap();
    let mut rng = Pcg32::new(0x5a7e, 7);
    for round in 0..4000 {
        let mut damaged = bytes.clone();
        match round % 4 {
            0 => {
                let at = rng.next_u32() as usize % damaged.len();
                damaged[at] ^= 1 << (rng.next_u32() % 8);
            }
            1 => {
                for _ in 0..=rng.next_u32() % 8 {
                    let at = rng.next_u32() as usize % damaged.len();
                    damaged[at] = rng.next_u32() as u8;
                }
            }
            2 => {
                let at = rng.next_u32() as usize % damaged.len();
                damaged.insert(at, rng.next_u32() as u8);
            }
            _ => {
                let len = rng.next_u32() as usize % 96;
                damaged = (0..len).map(|_| rng.next_u32() as u8).collect();
                if round % 8 == 3 {
                    damaged.splice(0..0, MAGIC);
                }
            }
        }
        match SaveFile::decode("fuzz", &damaged, BIG) {
            Ok(file) => assert_eq!(file.encode(BIG).unwrap(), damaged, "round {round}"),
            Err(error) => assert!(
                code(&error).starts_with("ATL-SAVE-"),
                "round {round}: {error}"
            ),
        }
        let _ = SaveFile::decode_header("fuzz", &damaged, BIG);
    }
}

/// RR-26: the id of the game is in the header when the game has one; a save without it has the
/// bytes it always had.
#[test]
fn the_id_of_the_game_is_in_the_header_only_when_there_is_one() {
    let plain = sample();
    let bytes = plain.encode(BIG).unwrap();
    assert!(!bytes.windows(2).any(|w| w == b"id"), "no field, no byte");
    assert_eq!(SaveFile::decode("s", &bytes, BIG).unwrap().id, "");
    let with = sample().with_id("demo-0123");
    let bytes = with.encode(BIG).unwrap();
    assert_eq!(SaveFile::decode("s", &bytes, BIG).unwrap(), with);
    let header = SaveFile::decode_header("s", &bytes, BIG).unwrap();
    assert_eq!(
        (header.game.as_str(), header.id.as_str()),
        ("demo", "demo-0123")
    );
}

/// The largest header and the most sections a save may have (`container.rs`).
const HEADER_CAP: usize = 1 << 20;
const SECTION_CAP: usize = 256;

/// A save file of this header, with the hash that goes with it.
fn with_header(header: &[u8]) -> Vec<u8> {
    let mut bytes = MAGIC.to_vec();
    bytes.extend_from_slice(&SAVE_VERSION.to_le_bytes());
    bytes.extend_from_slice(&u32::try_from(header.len()).unwrap().to_le_bytes());
    bytes.extend_from_slice(&atlas_math::fnv1a64(header).to_le_bytes());
    bytes.extend_from_slice(header);
    bytes
}

#[test]
fn a_save_header_over_its_cap_is_refused() {
    // Refused from the prefix alone: the header is not there, and nothing asked for it.
    let mut prefix = with_header(&[]);
    prefix[12..16].copy_from_slice(&(HEADER_CAP as u32 + 1).to_le_bytes());
    let error = SaveFile::decode_header("s", &prefix, u64::MAX).unwrap_err();
    assert_eq!(code(&error), "ATL-SAVE-0018", "{error}");
    assert!(error.to_string().contains(&HEADER_CAP.to_string()));
    prefix[12..16].copy_from_slice(&(HEADER_CAP as u32).to_le_bytes());
    let error = SaveFile::decode_header("s", &prefix, u64::MAX).unwrap_err();
    assert_eq!(code(&error), "ATL-SAVE-0002", "the cap itself: {error}");
    // The writer refuses what the reader would.
    let mut file = SaveFile::new("demo", "s");
    file.add_section(&"n".repeat(HEADER_CAP), Vec::new());
    let error = file.encode(u64::MAX).unwrap_err();
    assert_eq!(code(&error), "ATL-SAVE-0018", "{error}");
}

#[test]
fn a_save_with_a_million_sections_is_refused_at_once() {
    // A header like a real one whose list has a million empty structs, two bytes each.
    let empty = atlas_wire::encode(&atlas_reflect::Value::Struct(Vec::new())).unwrap();
    let sections =
        atlas_reflect::Value::List(vec![atlas_reflect::Value::Struct(Vec::new()); 1_000_000]);
    let header = atlas_wire::encode(&atlas_reflect::Value::Struct(vec![(
        "sections".into(),
        sections,
    )]))
    .unwrap();
    assert!(header.len() >= 1_000_000 * empty.len());
    let error = SaveFile::decode_header("s", &with_header(&header), BIG * 64).unwrap_err();
    assert_eq!(code(&error), "ATL-SAVE-0018", "{error}");

    // One section over the cap in a small header, on both sides.
    let mut file = SaveFile::new("demo", "s");
    for n in 0..SECTION_CAP {
        file.add_section(&format!("part{n}"), vec![1]);
    }
    let bytes = file.encode(BIG).unwrap();
    assert_eq!(SaveFile::decode("s", &bytes, BIG).unwrap(), file);
    file.add_section("over", vec![1]);
    let error = file.encode(BIG).unwrap_err();
    assert_eq!(code(&error), "ATL-SAVE-0018", "{error}");
    let header = atlas_wire::encode(&crate::container::header_value(&file.header())).unwrap();
    let error = SaveFile::decode_header("s", &with_header(&header), BIG).unwrap_err();
    assert_eq!(code(&error), "ATL-SAVE-0018", "{error}");
    assert!(error.to_string().contains("257 sections"), "{error}");
}

#[test]
fn a_section_named_twice_in_a_header_is_damage() {
    let mut header = sample().header();
    header.sections[1].name = "world".to_owned();
    let header = atlas_wire::encode(&crate::container::header_value(&header)).unwrap();
    let error = SaveFile::decode_header("s", &with_header(&header), BIG).unwrap_err();
    assert_eq!(code(&error), "ATL-SAVE-0003", "{error}");
}
