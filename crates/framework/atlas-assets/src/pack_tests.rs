//! Tests of the `atlaspack` writer and reader: round trip, determinism, sorted lookup and the
//! refusal of damaged bytes (fuzz-lite).

use std::collections::BTreeMap;

use atlas_core::fuzz::mutations;
use atlas_history::sha256;
use proptest::prelude::*;

use crate::{
    clip_path, product_path, Codec, EntryKind, Pack, PackManifest, PackReader, PackWriter,
    PACK_VERSION,
};

fn manifest() -> PackManifest {
    PackManifest {
        engine_version: "0.1.0".to_owned(),
        entry_scene: "scenes/main.atl".to_owned(),
        seed: 7,
        tick_rate: 60,
        features: vec!["physics".to_owned(), "audio".to_owned()],
    }
}

/// A small pack with an empty entry, a binary entry and the entry scene.
fn sample() -> Vec<u8> {
    let mut writer = PackWriter::new(manifest());
    writer
        .add(
            "scenes/main.atl",
            EntryKind::Scene,
            b"//! atlas scene 1\n{}\n".to_vec(),
        )
        .unwrap();
    writer
        .add("textures/rock.tex", EntryKind::Texture, (0..=255).collect())
        .unwrap();
    writer
        .add("scripts/empty.lua", EntryKind::Script, Vec::new())
        .unwrap();
    writer.finish().unwrap()
}

fn code(result: Result<PackReader<'_>, atlas_core::AtlasError>) -> String {
    match result {
        Ok(_) => "accepted".to_owned(),
        Err(error) => error.code().to_string(),
    }
}

/// Recomputes the table-of-contents hash of the header after a test edited the table.
fn rehash_toc(bytes: &mut [u8]) {
    let offset = usize::try_from(u64::from_le_bytes(bytes[20..28].try_into().unwrap())).unwrap();
    let size = usize::try_from(u64::from_le_bytes(bytes[28..36].try_into().unwrap())).unwrap();
    let hash = sha256(&bytes[offset..offset + size]);
    bytes[36..68].copy_from_slice(&hash);
}

/// Paths the writer accepts: the pattern can make a device name (`aux.a`, found by proptest on
/// 2026-12-01), which a project path refuses, so those are filtered out.
fn path_strategy() -> impl Strategy<Value = String> {
    "[a-z]{1,6}(/[a-zA-Z0-9_]{1,6}){0,2}\\.[a-z]{1,3}"
        .prop_filter("a project path", |p| crate::ProjectPath::new(p).is_ok())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn pack_round_trip_every_entry_byte_equal(
        entries in prop::collection::btree_map(path_strategy(), prop::collection::vec(any::<u8>(), 0..300), 0..12),
        kind in 0_u8..10,
        seed in any::<u64>(),
    ) {
        let mut entries: BTreeMap<String, Vec<u8>> = entries;
        entries.remove("manifest.atl");
        entries.insert("scenes/main.atl".to_owned(), b"{}".to_vec());
        let kind = EntryKind::from_code(kind).unwrap();
        let mut manifest = manifest();
        manifest.seed = seed;
        let mut writer = PackWriter::new(manifest.clone());
        for (path, data) in &entries {
            writer.add(path, kind, data.clone()).unwrap();
        }
        let bytes = writer.finish().unwrap();
        let reader = PackReader::open("game.atlaspack", &bytes).unwrap();
        for (path, data) in &entries {
            prop_assert_eq!(reader.entry(path), Some(data.as_slice()));
        }
        // Every entry plus the manifest, each with its kind.
        prop_assert_eq!(reader.entries().count(), entries.len() + 1);
        for info in reader.entries().filter(|info| info.path != "manifest.atl") {
            prop_assert_eq!(info.kind, kind);
            prop_assert_eq!(info.hash, sha256(&entries[info.path.as_str()]));
        }
        manifest.features.sort();
        prop_assert_eq!(reader.manifest(), &manifest);
    }
}

#[test]
fn pack_bytes_identical_for_the_same_input() {
    let first = sample();
    let mut writer = PackWriter::new(PackManifest {
        features: vec!["audio".to_owned(), "physics".to_owned(), "audio".to_owned()],
        ..manifest()
    });
    writer
        .add("scripts/empty.lua", EntryKind::Script, Vec::new())
        .unwrap();
    writer
        .add("textures/rock.tex", EntryKind::Texture, (0..=255).collect())
        .unwrap();
    writer
        .add(
            "scenes/main.atl",
            EntryKind::Scene,
            b"//! atlas scene 1\n{}\n".to_vec(),
        )
        .unwrap();
    assert_eq!(writer.finish().unwrap(), first);
    assert_eq!(sample(), first);
    // Every entry starts on a 16-byte boundary.
    let reader = PackReader::open("game.atlaspack", &first).unwrap();
    for info in reader.entries() {
        assert_eq!(info.offset % 16, 0, "{}", info.path);
    }
}

#[test]
fn pack_lookup_is_by_sorted_path() {
    let mut writer = PackWriter::new(manifest());
    for path in ["b", "a/b", "a", "B", "a.b", "scenes/main.atl", "a/a"] {
        writer
            .add(path, EntryKind::Other, path.as_bytes().to_vec())
            .unwrap();
    }
    let bytes = writer.finish().unwrap();
    let reader = PackReader::open("game.atlaspack", &bytes).unwrap();
    let paths: Vec<&str> = reader.entries().map(|info| info.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            "B",
            "a",
            "a.b",
            "a/a",
            "a/b",
            "b",
            "manifest.atl",
            "scenes/main.atl"
        ]
    );
    for path in ["b", "a/b", "a", "B", "a.b", "a/a"] {
        assert_eq!(reader.entry(path), Some(path.as_bytes()), "{path}");
    }
    for missing in ["", "A", "a/", "c", "a/c", "manifest", "scenes/main"] {
        assert_eq!(reader.entry(missing), None, "{missing}");
    }
    assert!(reader
        .entry("manifest.atl")
        .is_some_and(|text| text.starts_with(b"//! atlas pack_manifest 1")));

    // A table whose rows are out of order is refused (the lookup is a binary search).
    let mut writer = PackWriter::new(manifest());
    writer.add("a", EntryKind::Other, vec![1]).unwrap();
    writer.add("b", EntryKind::Other, vec![2]).unwrap();
    writer
        .add("scenes/main.atl", EntryKind::Scene, b"{}".to_vec())
        .unwrap();
    let mut bytes = writer.finish().unwrap();
    let toc = usize::try_from(u64::from_le_bytes(bytes[20..28].try_into().unwrap())).unwrap();
    // The rows of `a` and `b` have the same length: swap them.
    let row = 2 + 1 + 2 + 8 + 8 + 8 + 32;
    let (first, second) = bytes[toc..toc + 2 * row].split_at_mut(row);
    first.swap_with_slice(second);
    rehash_toc(&mut bytes);
    assert_eq!(
        code(PackReader::open("game.atlaspack", &bytes)),
        "ATL-PACK-0002"
    );
}

#[test]
fn pack_truncated_or_flipped_is_a_coded_error_not_a_panic() {
    let bytes = sample();
    let reader = PackReader::open("game.atlaspack", &bytes).unwrap();
    assert_eq!(reader.entries().count(), 4);
    for length in 0..bytes.len() {
        let result = code(PackReader::open("game.atlaspack", &bytes[..length]));
        assert!(result.starts_with("ATL-PACK-"), "cut at {length}: {result}");
    }
    let mut longer = bytes.clone();
    longer.push(0);
    assert_eq!(
        code(PackReader::open("game.atlaspack", &longer)),
        "ATL-PACK-0002"
    );
    // Every changed bit of every byte is seen: the header fields, the padding, the entries and
    // the table (through its hash).
    for index in 0..bytes.len() {
        for mask in [0x01_u8, 0x80] {
            let mut damaged = bytes.clone();
            damaged[index] ^= mask;
            let result = code(PackReader::open("game.atlaspack", &damaged));
            assert!(
                result.starts_with("ATL-PACK-") || result == "ATL-FORMAT-0007",
                "byte {index} mask {mask:#x}: {result}"
            );
        }
    }
    // Random damage, including inserted and removed bytes, never panics.
    for damaged in mutations(&bytes, 3000) {
        let _ = PackReader::open("game.atlaspack", &damaged);
    }
}

#[test]
fn pack_header_lies_are_refused_without_large_allocations() {
    let bytes = sample();
    // A count far above what the table can hold.
    let mut damaged = bytes.clone();
    damaged[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(
        code(PackReader::open("game.atlaspack", &damaged)),
        "ATL-PACK-0002"
    );
    // The bound is exact: a row takes 61 bytes at least, so one count more than the table size
    // over 61 is refused before anything is read or allocated, and that count itself is not.
    let mut writer = PackWriter::new(manifest());
    for n in 0..60 {
        writer
            .add(&format!("dir/f{n:03}.bin"), EntryKind::Other, vec![1])
            .unwrap();
    }
    writer
        .add("scenes/main.atl", EntryKind::Scene, b"{}".to_vec())
        .unwrap();
    let bytes = writer.finish().unwrap();
    let toc = usize::try_from(u64::from_le_bytes(bytes[28..36].try_into().unwrap())).unwrap();
    let most = toc / 61;
    assert!(
        toc / 60 > most,
        "the table of {toc} bytes is too small to tell 60 from 61"
    );
    for (count, refused) in [(most + 1, true), (most, false)] {
        let mut damaged = bytes.clone();
        damaged[16..20].copy_from_slice(&u32::try_from(count).unwrap().to_le_bytes());
        let error = PackReader::open("game.atlaspack", &damaged).err().unwrap();
        assert_eq!(error.code().to_string(), "ATL-PACK-0002");
        assert_eq!(
            error.to_string().contains("cannot hold"),
            refused,
            "count {count}: {error}"
        );
    }
    // A table that starts past the end.
    let mut damaged = bytes.clone();
    damaged[20..28].copy_from_slice(&u64::MAX.to_le_bytes());
    assert_eq!(
        code(PackReader::open("game.atlaspack", &damaged)),
        "ATL-PACK-0002"
    );
    // Not a pack at all.
    assert_eq!(
        code(PackReader::open(
            "notes.txt",
            b"just some text, long enough to fill a header...."
        )),
        "ATL-PACK-0001"
    );
    assert_eq!(code(PackReader::open("empty", b"")), "ATL-PACK-0001");
}

#[test]
fn pack_entry_hash_mismatch_is_a_coded_error() {
    let mut bytes = sample();
    let reader = PackReader::open("game.atlaspack", &bytes).unwrap();
    let info = reader
        .entries()
        .find(|info| info.path == "textures/rock.tex")
        .unwrap();
    let at = usize::try_from(info.offset).unwrap() + 100;
    bytes[at] ^= 0xff;
    let error = PackReader::open("game.atlaspack", &bytes).err().unwrap();
    assert_eq!(error.code().to_string(), "ATL-PACK-0003");
    assert!(error.to_string().contains("textures/rock.tex"), "{error}");
}

#[test]
fn pack_newer_version_is_atl_format_0007() {
    let mut bytes = sample();
    assert_eq!(&bytes[8..12], &PACK_VERSION.to_le_bytes());
    bytes[8..12].copy_from_slice(&(PACK_VERSION + 1).to_le_bytes());
    assert_eq!(
        code(PackReader::open("game.atlaspack", &bytes)),
        "ATL-FORMAT-0007"
    );
    bytes[8..12].copy_from_slice(&0_u32.to_le_bytes());
    assert_eq!(
        code(PackReader::open("game.atlaspack", &bytes)),
        "ATL-PACK-0002"
    );
}

#[test]
fn pack_writer_refuses_bad_input() {
    let mut writer = PackWriter::new(manifest());
    writer.add("a", EntryKind::Other, vec![1]).unwrap();
    let duplicate = writer.add("a", EntryKind::Other, vec![2]).err().unwrap();
    assert_eq!(duplicate.code().to_string(), "ATL-PACK-0006");
    let reserved = writer
        .add("manifest.atl", EntryKind::Document, vec![2])
        .err()
        .unwrap();
    assert_eq!(reserved.code().to_string(), "ATL-PACK-0006");
    let bad = writer.add("../x", EntryKind::Other, vec![2]).err().unwrap();
    assert_eq!(bad.code().to_string(), "ATL-ASSET-0003");
    // The entry scene is not in the pack.
    let missing = writer.finish().err().unwrap();
    assert_eq!(missing.code().to_string(), "ATL-PACK-0004");

    for broken in [
        PackManifest {
            tick_rate: 0,
            ..manifest()
        },
        PackManifest {
            engine_version: String::new(),
            ..manifest()
        },
        PackManifest {
            engine_version: "1.0\n".to_owned(),
            ..manifest()
        },
        PackManifest {
            features: vec!["Physics".to_owned()],
            ..manifest()
        },
        PackManifest {
            features: vec![String::new()],
            ..manifest()
        },
        PackManifest {
            entry_scene: "../main.atl".to_owned(),
            ..manifest()
        },
    ] {
        let mut writer = PackWriter::new(broken.clone());
        writer
            .add("scenes/main.atl", EntryKind::Scene, b"{}".to_vec())
            .unwrap();
        assert_eq!(
            writer.finish().err().unwrap().code().to_string(),
            "ATL-PACK-0004",
            "{broken:?}"
        );
    }
}

#[test]
fn pack_names_a_missing_feature() {
    let bytes = sample();
    let reader = PackReader::open("game.atlaspack", &bytes).unwrap();
    assert!(reader
        .manifest()
        .check_features("game.atlaspack", &["audio", "physics", "lua"])
        .is_ok());
    let error = reader
        .manifest()
        .check_features("game.atlaspack", &["audio"])
        .err()
        .unwrap();
    assert_eq!(error.code().to_string(), "ATL-PACK-0005");
    assert!(error.to_string().contains("physics"), "{error}");
}

#[test]
fn entry_kind_codes_round_trip() {
    for code in 0..14 {
        assert_eq!(EntryKind::from_code(code).unwrap().code(), code);
    }
    assert_eq!(EntryKind::from_code(14), None);
    assert_eq!(EntryKind::from_code(255), None);
}

#[test]
fn a_product_has_an_entry_of_its_own_beside_its_source() {
    let path = |kind| product_path("models/hero.glb", kind);
    assert_eq!(path(EntryKind::Model).unwrap(), "models/hero.glb.model");
    assert_eq!(path(EntryKind::Picture).unwrap(), "models/hero.glb.picture");
    assert_eq!(
        path(EntryKind::Skeleton).unwrap(),
        "models/hero.glb.skeleton"
    );
    let sound = product_path("sounds/step.wav", EntryKind::CookedSound);
    assert_eq!(sound.unwrap(), "sounds/step.wav.sound");
    for code in 0..8 {
        assert_eq!(path(EntryKind::from_code(code).unwrap()), None, "{code}");
    }
    // A model has many clips: their paths have the name of each.
    assert_eq!(path(EntryKind::Clip), None);
}

#[test]
fn each_clip_has_a_path_of_its_own_whatever_its_name() {
    let of = |clip: &str| clip_path("models/hero.glb", clip);
    assert_eq!(of("Walk"), "models/hero.glb.Walk.clip");
    assert_eq!(of("run-2_b"), "models/hero.glb.run-2_b.clip");
    assert_eq!(of("a.b c"), "models/hero.glb.a~2eb~20c.clip");
    assert_eq!(of("a~2eb"), "models/hero.glb.a~7e2eb.clip");
    assert_eq!(of("\u{e9}"), "models/hero.glb.~c3~a9.clip");
    assert_eq!(of("../x:\\"), "models/hero.glb.~2e~2e~2fx~3a~5c.clip");
    let names = [
        "", ".", "..", "/", "Walk", "walk", "CON", "a b", "a", "~61", "clip/a",
    ];
    let paths: std::collections::BTreeSet<String> = names.iter().map(|n| of(n)).collect();
    assert_eq!(paths.len(), names.len(), "{paths:?}");
    for path in paths {
        assert!(crate::ProjectPath::new(&path).is_ok(), "{path}");
    }
}

/// Fuzz-lite over a pack with every product kind: coded refusals only.
#[test]
fn damaged_packs_with_products_are_refused_with_a_code() {
    let mut writer = PackWriter::new(manifest());
    let scene = b"//! atlas scene 1\n{}\n".to_vec();
    writer
        .add("scenes/main.atl", EntryKind::Scene, scene)
        .unwrap();
    for (path, kind) in [
        ("models/a.glb.model", EntryKind::Model),
        ("models/a.glb.skeleton", EntryKind::Skeleton),
        ("models/a.glb.Walk.clip", EntryKind::Clip),
        ("pictures/a.png.picture", EntryKind::Picture),
        ("sounds/a.wav.sound", EntryKind::CookedSound),
    ] {
        writer.add(path, kind, (0..64).collect()).unwrap();
    }
    let whole = writer.finish().unwrap();
    assert_eq!(code(PackReader::open("game.atlaspack", &whole)), "accepted");
    for bytes in mutations(&whole, 5_000) {
        let found = code(PackReader::open("game.atlaspack", &bytes));
        assert!(
            bytes == whole || found.starts_with("ATL-PACK-") || found.starts_with("ATL-FORMAT-"),
            "{found}"
        );
    }
}

/// Text of `len` bytes that shrinks well.
fn long_text(len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(len);
    let mut n = 0_u32;
    while out.len() < len {
        out.extend_from_slice(format!("{{ id: \"ent_{n:05}\", x: {}.5 }}\n", n % 97).as_bytes());
        n += 1;
    }
    out.truncate(len);
    out
}

/// A pack with a text entry of three blocks, a small text entry and the entry scene.
fn compressed_sample(writer: PackWriter) -> Vec<u8> {
    let mut writer = writer;
    writer
        .add("scenes/main.atl", EntryKind::Scene, b"{}".to_vec())
        .unwrap();
    writer
        .add("docs/big.txt", EntryKind::Other, long_text(300_000))
        .unwrap();
    writer
        .add("docs/small.txt", EntryKind::Other, long_text(2_000))
        .unwrap();
    writer.finish().unwrap()
}

fn row<'a>(reader: &'a PackReader<'_>, path: &str) -> &'a crate::PackEntry {
    reader.entries().find(|info| info.path == path).unwrap()
}

/// What `read` of a lazily checked pack gives, as an error code or the bytes.
fn lazy(pack: &Pack, path: &str) -> Result<Option<Vec<u8>>, String> {
    pack.read(path)
        .map(|data| data.map(std::borrow::Cow::into_owned))
        .map_err(|error| error.code().to_string())
}

#[test]
fn text_entries_are_stored_in_blocks_and_read_back() {
    let bytes = compressed_sample(PackWriter::new(manifest()));
    let reader = PackReader::open("game.atlaspack", &bytes).unwrap();
    let big = row(&reader, "docs/big.txt");
    assert_eq!(big.codec, Codec::Blocks);
    assert_eq!(big.size, 300_000);
    assert!(big.stored * 3 < big.size, "{}", big.stored);
    assert_eq!(big.hash, sha256(&long_text(300_000)));
    assert_eq!(reader.entry("docs/big.txt").unwrap(), long_text(300_000));
    assert_eq!(reader.entry("docs/small.txt").unwrap(), long_text(2_000));
    // The scene of two bytes does not shrink: it is stored.
    assert_eq!(row(&reader, "scenes/main.atl").codec, Codec::Stored);
    assert_eq!(reader.entry("scenes/main.atl").unwrap(), b"{}");
    // A writer told to store keeps every entry as it is, and both packs hold the same data.
    let stored = compressed_sample(PackWriter::new(manifest()).store_only());
    let plain = PackReader::open("game.atlaspack", &stored).unwrap();
    assert!(plain.entries().all(|info| info.codec == Codec::Stored));
    assert!(
        bytes.len() * 3 < stored.len(),
        "{} {}",
        bytes.len(),
        stored.len()
    );
    for info in plain.entries() {
        assert_eq!(plain.entry(&info.path), reader.entry(&info.path));
        assert_eq!(info.hash, row(&reader, &info.path).hash, "{}", info.path);
    }
}

#[test]
fn the_same_input_gives_the_same_pack() {
    let first = compressed_sample(PackWriter::new(manifest()));
    assert_eq!(compressed_sample(PackWriter::new(manifest())), first);
    assert_eq!(&first[8..12], &PACK_VERSION.to_le_bytes());
}

/// A pack opens without reading its entries; an entry whose data was changed is refused when it
/// is first read, by its path, and the other entries still read.
#[test]
fn an_entry_is_checked_at_its_first_read() {
    let mut bytes = sample();
    let at = {
        let reader = PackReader::open("game.atlaspack", &bytes).unwrap();
        usize::try_from(row(&reader, "textures/rock.tex").offset).unwrap() + 100
    };
    bytes[at] ^= 0xff;
    assert_eq!(
        code(PackReader::open("game.atlaspack", &bytes)),
        "ATL-PACK-0003"
    );
    let pack = Pack::open("game.atlaspack", bytes.into()).unwrap();
    assert_eq!(pack.manifest().seed, 7);
    assert_eq!(
        lazy(&pack, "textures/rock.tex"),
        Err("ATL-PACK-0003".into())
    );
    // Asked again, it is refused again: a refused entry is never marked checked.
    assert_eq!(
        lazy(&pack, "textures/rock.tex"),
        Err("ATL-PACK-0003".into())
    );
    let scene = lazy(&pack, "scenes/main.atl").unwrap().unwrap();
    assert_eq!(scene, b"//! atlas scene 1\n{}\n");
    assert_eq!(lazy(&pack, "scenes/none.atl"), Ok(None));
    let error = pack.read("textures/rock.tex").err().unwrap();
    assert!(error.to_string().contains("textures/rock.tex"), "{error}");
}

/// A changed byte inside the second block of a compressed entry: the pack opens, the other
/// entries read, and that entry is refused with a code at its first read.
#[test]
fn a_corrupt_block_is_found_at_its_first_read() {
    let whole = compressed_sample(PackWriter::new(manifest()));
    let (start, first_block) = {
        let reader = PackReader::open("game.atlaspack", &whole).unwrap();
        let start = usize::try_from(row(&reader, "docs/big.txt").offset).unwrap();
        let length = u32::from_le_bytes(whole[start..start + 4].try_into().unwrap());
        (start, usize::try_from(length).unwrap())
    };
    // After the table of three lengths and the first block, a few bytes into the second.
    let second = start + 3 * 4 + first_block + 20;
    for mask in [0x01_u8, 0x40, 0xff] {
        let mut bytes = whole.clone();
        bytes[second] ^= mask;
        assert_eq!(
            code(PackReader::open("game.atlaspack", &bytes)),
            "ATL-PACK-0003",
            "{mask:#x}"
        );
        let pack = Pack::open("game.atlaspack", bytes.into()).unwrap();
        assert_eq!(
            lazy(&pack, "docs/small.txt").unwrap().unwrap(),
            long_text(2_000)
        );
        assert_eq!(lazy(&pack, "docs/big.txt"), Err("ATL-PACK-0003".into()));
    }
    // Damage anywhere in the pack is a code at the opening or at the first read, never a panic.
    for bytes in mutations(&whole, 2_000) {
        let Ok(pack) = Pack::open("game.atlaspack", bytes.clone().into()) else {
            continue;
        };
        let all_read = ["docs/big.txt", "docs/small.txt", "scenes/main.atl"]
            .iter()
            .all(|path| lazy(&pack, path).is_ok());
        let checked = code(PackReader::open("game.atlaspack", &bytes));
        assert_eq!(all_read, checked == "accepted", "{checked}");
    }
}

/// An entry read twice gives the same bytes; the second read of a stored entry is not hashed
/// again, so it borrows the pack.
#[test]
fn a_checked_entry_is_read_again_without_a_copy() {
    let bytes = sample();
    let pack = Pack::open("game.atlaspack", bytes.into()).unwrap();
    for _ in 0..2 {
        let data = pack.read("textures/rock.tex").unwrap().unwrap();
        assert!(matches!(data, std::borrow::Cow::Borrowed(_)));
        assert_eq!(&*data, (0..=255).collect::<Vec<u8>>().as_slice());
    }
    let rows: Vec<&str> = pack.entries().map(|info| info.path.as_str()).collect();
    assert_eq!(
        rows,
        [
            "manifest.atl",
            "scenes/main.atl",
            "scripts/empty.lua",
            "textures/rock.tex"
        ]
    );
}

/// Some files of a pack on disk are read without the rest of it.
#[test]
fn a_pack_file_gives_one_entry_without_reading_the_others() {
    let dir = std::env::temp_dir().join(format!("atlas-pack-file-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("game.atlaspack");
    let mut writer = PackWriter::new(manifest());
    let long = b"a text that is much the same a text that is much the same ".repeat(99);
    let rock = vec![7, 8, 9];
    for (name, kind, data) in [
        ("scenes/main.atl", EntryKind::Scene, long.clone()),
        ("textures/rock.tex", EntryKind::Texture, rock.clone()),
    ] {
        writer.add(name, kind, data).unwrap();
    }
    let whole = writer.finish().unwrap();
    let open = |bytes: &[u8]| {
        std::fs::write(&path, bytes).unwrap();
        crate::PackFile::open(&path)
    };
    let mut file = open(&whole).unwrap();
    assert_eq!(file.read("scenes/main.atl").unwrap().as_ref(), Some(&long));
    assert_eq!(
        file.read("textures/rock.tex").unwrap().as_ref(),
        Some(&rock)
    );
    assert_eq!(file.read("textures/none.tex").unwrap(), None);
    // A damaged entry is refused, and the ones beside it are read.
    let mut damaged = whole.clone();
    let at = whole.windows(3).position(|w| w == [7, 8, 9]).unwrap();
    damaged[at] ^= 1;
    let mut file = open(&damaged).unwrap();
    let refused = file.read("textures/rock.tex").unwrap_err();
    assert_eq!(refused.code().to_string(), "ATL-PACK-0003");
    assert!(file.read("scenes/main.atl").unwrap().is_some());
    drop(file);
    let longer = open(&[whole.as_slice(), b"more"].concat()).unwrap_err();
    assert_eq!(longer.code().to_string(), "ATL-PACK-0002");
    // Damaged bytes never panic, and never give other data.
    for bytes in mutations(&whole, 300) {
        if let Ok(mut file) = open(&bytes) {
            for (row, data) in [("scenes/main.atl", &long), ("textures/rock.tex", &rock)] {
                if let Ok(read) = file.read(row) {
                    assert_eq!(read.as_ref(), Some(data));
                }
            }
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

/// `bytes` with the size its table states for the entry `path` replaced.
fn with_size(bytes: &[u8], path: &str, size: u64) -> Vec<u8> {
    let mut bytes = bytes.to_vec();
    let toc = usize::try_from(u64::from_le_bytes(bytes[20..28].try_into().unwrap())).unwrap();
    let name = bytes[toc..]
        .windows(path.len())
        .position(|w| w == path.as_bytes())
        .unwrap();
    // After the path: kind 1, codec 1, offset 8, stored size 8, then the size.
    let at = toc + name + path.len() + 18;
    bytes[at..at + 8].copy_from_slice(&size.to_le_bytes());
    rehash_toc(&mut bytes);
    bytes
}

#[test]
fn a_pack_entry_that_expands_past_its_cap_is_refused_before_decoding() {
    let dir = std::env::temp_dir().join(format!("atlas-pack-cap-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("game.atlaspack");
    // The codes the three readers open a pack with; the lazy ones decode no entry when they do.
    let codes = |bytes: &[u8]| {
        std::fs::write(&path, bytes).unwrap();
        let word = |error: atlas_core::AtlasError| (error.code().to_string(), error.to_string());
        [
            PackReader::open("game", bytes).map(drop).map_err(word),
            Pack::open("game", bytes.into()).map(drop).map_err(word),
            crate::PackFile::open(&path).map(drop).map_err(word),
        ]
    };
    // More than any body of its stored size can give.
    let small = compressed_sample(PackWriter::new(manifest()));
    let stored = row(&PackReader::open("game", &small).unwrap(), "docs/big.txt").stored;
    // More than one entry may have, stored in enough bytes to give it.
    let mut data = Vec::new();
    let mut state = 1_u64;
    while data.len() < 2_200_000 {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        data.extend_from_slice(&state.to_le_bytes()[4..]);
    }
    data.resize(4_400_000, 0);
    let mut writer = PackWriter::new(manifest());
    writer
        .add("scenes/main.atl", EntryKind::Scene, b"{}".to_vec())
        .unwrap();
    writer.add("docs/big.txt", EntryKind::Other, data).unwrap();
    let large = writer.finish().unwrap();
    for (pack, size) in [(&small, stored * 255 + 1), (&large, (512 << 20) + 1)] {
        assert!(codes(pack).iter().all(Result::is_ok));
        for refused in codes(&with_size(pack, "docs/big.txt", size)) {
            let (code, text) = refused.unwrap_err();
            assert_eq!(code, "ATL-PACK-0002", "{text}");
            assert!(
                text.contains("docs/big.txt") && text.contains(&size.to_string()),
                "{text}"
            );
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
