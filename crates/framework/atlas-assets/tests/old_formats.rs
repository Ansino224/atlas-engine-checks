//! Old pack fixtures still load (docs/design/foundations/format-upgrades.md): every released
//! version of the `atlaspack` format under `tests/fixtures/formats/pack/` reads, with its entries
//! and its manifest.

use atlas_assets::{Codec, EntryKind, Pack, PackManifest, PackReader, PackWriter, PACK_VERSION};
use atlas_history::sha256;

const V1: &[u8] = include_bytes!("fixtures/formats/pack/v1/game.atlaspack");

const V2: &[u8] = include_bytes!("fixtures/formats/pack/v2/game.atlaspack");

const V3: &[u8] = include_bytes!("fixtures/formats/pack/v3/game.atlaspack");

const V4: &[u8] = include_bytes!("fixtures/formats/pack/v4/game.atlaspack");

const V5: &[u8] = include_bytes!("fixtures/formats/pack/v5/game.atlaspack");

const V6: &[u8] = include_bytes!("fixtures/formats/pack/v6/game.atlaspack");

const FILE: &str = "game.atlaspack";

const SCENE: &[u8] = b"//! atlas scene 1\n{}\n";

/// The four entries of the version 2 fixture.
const V2_ENTRIES: [(&str, EntryKind); 4] = [
    ("models/hero.glb.model", EntryKind::Model),
    ("pictures/wood.png.picture", EntryKind::Picture),
    ("scenes/main.atl", EntryKind::Scene),
    ("textures/rock.tex", EntryKind::Texture),
];

/// The six entries of the version 3 fixture.
const V3_ENTRIES: [(&str, EntryKind); 6] = [
    ("models/hero.glb.Walk.clip", EntryKind::Clip),
    ("models/hero.glb.model", EntryKind::Model),
    ("models/hero.glb.skeleton", EntryKind::Skeleton),
    ("pictures/wood.png.picture", EntryKind::Picture),
    ("scenes/main.atl", EntryKind::Scene),
    ("textures/rock.tex", EntryKind::Texture),
];

/// The seven entries of the version 4 fixture.
const V4_ENTRIES: [(&str, EntryKind); 7] = [
    ("models/hero.glb.Walk.clip", EntryKind::Clip),
    ("models/hero.glb.model", EntryKind::Model),
    ("models/hero.glb.skeleton", EntryKind::Skeleton),
    ("pictures/wood.png.picture", EntryKind::Picture),
    ("scenes/main.atl", EntryKind::Scene),
    ("sounds/hit.wav.sound", EntryKind::CookedSound),
    ("textures/rock.tex", EntryKind::Texture),
];

/// The eight entries of the version 5 fixture: a text of two blocks is stored in blocks.
const V5_ENTRIES: [(&str, EntryKind); 8] = [
    ("docs/long.txt", EntryKind::Other),
    ("models/hero.glb.Walk.clip", EntryKind::Clip),
    ("models/hero.glb.model", EntryKind::Model),
    ("models/hero.glb.skeleton", EntryKind::Skeleton),
    ("pictures/wood.png.picture", EntryKind::Picture),
    ("scenes/main.atl", EntryKind::Scene),
    ("sounds/hit.wav.sound", EntryKind::CookedSound),
    ("textures/rock.tex", EntryKind::Texture),
];

/// The nine entries of the version 6 fixture.
const V6_ENTRIES: [(&str, EntryKind); 9] = [
    ("docs/long.txt", EntryKind::Other),
    ("models/hero.glb.Walk.clip", EntryKind::Clip),
    ("models/hero.glb.model", EntryKind::Model),
    ("models/hero.glb.skeleton", EntryKind::Skeleton),
    ("pictures/wood.png.picture", EntryKind::Picture),
    ("scenes/main.atl", EntryKind::Scene),
    ("scenes/main.atl.cooked", EntryKind::CookedScene),
    ("sounds/hit.wav.sound", EntryKind::CookedSound),
    ("textures/rock.tex", EntryKind::Texture),
];

/// The data of an entry of the fixtures.
fn data(path: &str) -> Vec<u8> {
    match path {
        "scenes/main.atl" => SCENE.to_vec(),
        "textures/rock.tex" => (0..=255).collect(),
        "docs/long.txt" => (0..20_000)
            .flat_map(|n: u32| format!("line {}\n", n % 16).into_bytes())
            .collect(),
        _ => path.as_bytes().to_vec(),
    }
}

fn manifest() -> PackManifest {
    PackManifest {
        engine_version: "0.1.0".to_owned(),
        entry_scene: "scenes/main.atl".to_owned(),
        seed: 42,
        tick_rate: 60,
        features: vec!["audio".to_owned(), "physics".to_owned()],
    }
}

fn check(reader: &PackReader<'_>, entries: &[(&str, EntryKind)]) {
    let found: Vec<(&str, EntryKind)> = reader
        .entries()
        .filter(|e| e.path != "manifest.atl")
        .map(|e| (e.path.as_str(), e.kind))
        .collect();
    assert_eq!(found, entries);
    for (path, _) in entries {
        assert_eq!(reader.entry(path), Some(data(path).as_slice()), "{path}");
    }
    assert_eq!(reader.manifest(), &manifest());
}

#[test]
fn old_pack_fixtures_load() {
    check(&PackReader::open(FILE, V1).unwrap(), &V2_ENTRIES[2..]);
    check(&PackReader::open(FILE, V2).unwrap(), &V2_ENTRIES);
    check(&PackReader::open(FILE, V3).unwrap(), &V3_ENTRIES);
    check(&PackReader::open(FILE, V4).unwrap(), &V4_ENTRIES);
    check(&PackReader::open(FILE, V5).unwrap(), &V5_ENTRIES);
    check(&PackReader::open(FILE, V6).unwrap(), &V6_ENTRIES);
}

/// Every old pack also opens in the reader a run uses, which checks each entry at its first read,
/// and gives the same entries, kinds, bytes and manifest.
#[test]
fn an_old_pack_still_opens() {
    for (bytes, entries) in [
        (V1, &V2_ENTRIES[2..]),
        (V2, &V2_ENTRIES[..]),
        (V3, &V3_ENTRIES[..]),
        (V4, &V4_ENTRIES[..]),
        (V5, &V5_ENTRIES[..]),
        (V6, &V6_ENTRIES[..]),
    ] {
        let pack = Pack::open(FILE, bytes.into()).unwrap();
        let found: Vec<(&str, EntryKind)> = pack
            .entries()
            .filter(|e| e.path != "manifest.atl")
            .map(|e| (e.path.as_str(), e.kind))
            .collect();
        assert_eq!(found, entries);
        for (path, _) in entries {
            let got = pack.read(path).unwrap().unwrap();
            assert_eq!(*got, *data(path), "{path}");
        }
        for entry in pack.entries().filter(|e| e.path != "manifest.atl") {
            let blocks = entry.path == "docs/long.txt";
            assert_eq!(entry.codec == Codec::Blocks, blocks, "{}", entry.path);
        }
        assert_eq!(pack.manifest(), &manifest());
    }
}

/// A version 1 pack opens with its sources as they are, and the kinds of version 2 are not in it.
#[test]
fn pack_v1_fixture() {
    assert_eq!(V1[8..12], 1_u32.to_le_bytes());
    assert_eq!(V2[8..12], 2_u32.to_le_bytes());
    check(&PackReader::open(FILE, V1).unwrap(), &V2_ENTRIES[2..]);
    accepts_kinds(V1, 7);
}

/// A version 2 pack opens with its entries as they are, and the kinds of version 3 are not in it.
#[test]
fn pack_v2_fixture() {
    assert_eq!(V3[8..12], 3_u32.to_le_bytes());
    check(&PackReader::open(FILE, V2).unwrap(), &V2_ENTRIES);
    accepts_kinds(V2, 9);
}

/// A version 3 pack opens with its entries as they are, and the kind of version 4 is not in it.
#[test]
fn pack_v3_fixture() {
    assert_eq!(V4[8..12], 4_u32.to_le_bytes());
    check(&PackReader::open(FILE, V3).unwrap(), &V3_ENTRIES);
    accepts_kinds(V3, 11);
    accepts_kinds(V4, 12);
}

/// A version 4 pack whose row says codec 1 is refused: blocks came with version 5.
#[test]
fn pack_v4_fixture() {
    assert_eq!(V5[8..12], 5_u32.to_le_bytes());
    check(&PackReader::open(FILE, V4).unwrap(), &V4_ENTRIES);
    accepts_kinds(V5, 12);
    let toc = usize::try_from(u64::from_le_bytes(V4[20..28].try_into().unwrap())).unwrap();
    let path = b"scenes/main.atl";
    let row = V4[toc..]
        .windows(path.len())
        .position(|w| w == path)
        .unwrap();
    // The codec byte is after the kind.
    let at = toc + row + path.len() + 1;
    let mut bytes = V4.to_vec();
    bytes[at] = 1;
    let hash = sha256(&bytes[toc..]);
    bytes[36..68].copy_from_slice(&hash);
    let error = PackReader::open(FILE, &bytes).err().unwrap();
    assert_eq!(error.code().to_string(), "ATL-PACK-0002");
    assert!(error.to_string().contains("unknown codec 1"), "{error}");
}

/// A version 5 pack opens with its entries as they are, and the kind of version 6 is not in it.
#[test]
fn pack_v5_fixture() {
    assert_eq!(V6[8..12], 6_u32.to_le_bytes());
    check(&PackReader::open(FILE, V5).unwrap(), &V5_ENTRIES);
    accepts_kinds(V5, 12);
    accepts_kinds(V6, 13);
}

/// `pack` with the kind of its scene changed opens for the kinds up to `last` and no other.
#[expect(clippy::unwrap_used, reason = "a test helper may unwrap")]
fn accepts_kinds(pack: &[u8], last: u8) {
    let toc = usize::try_from(u64::from_le_bytes(pack[20..28].try_into().unwrap())).unwrap();
    // The byte of the kind is after the path in the table.
    let path = b"scenes/main.atl";
    let row = pack[toc..]
        .windows(path.len())
        .position(|w| w == path)
        .unwrap();
    let kind = toc + row + path.len();
    assert_eq!(pack[kind], EntryKind::Scene.code());
    for code in 1..=14 {
        let mut bytes = pack.to_vec();
        bytes[kind] = code;
        let hash = sha256(&bytes[toc..]);
        bytes[36..68].copy_from_slice(&hash);
        match PackReader::open(FILE, &bytes) {
            Ok(_) => assert!(code <= last, "kind {code}"),
            Err(error) => {
                assert!(code > last, "kind {code}: {error}");
                assert_eq!(error.code().to_string(), "ATL-PACK-0002");
            }
        }
    }
}

/// While the writer writes version 6, the same input gives the fixture's bytes exactly: the
/// layout and the codec did not drift without a version change.
#[test]
fn the_v6_writer_still_writes_the_fixture() {
    if PACK_VERSION != 6 {
        return;
    }
    let mut writer = PackWriter::new(manifest());
    for (path, kind) in V6_ENTRIES {
        writer.add(path, kind, data(path)).unwrap();
    }
    assert_eq!(writer.finish().unwrap(), V6);
}
