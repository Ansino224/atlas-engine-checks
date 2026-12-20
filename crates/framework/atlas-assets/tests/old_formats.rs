//! Old pack fixtures still load (docs/design/foundations/format-upgrades.md): every released
//! version of the `atlaspack` format under `tests/fixtures/formats/pack/` reads, with its entries
//! and its manifest.

use atlas_assets::{EntryKind, PackManifest, PackReader, PackWriter, PACK_VERSION};
use atlas_history::sha256;

const V1: &[u8] = include_bytes!("fixtures/formats/pack/v1/game.atlaspack");

const V2: &[u8] = include_bytes!("fixtures/formats/pack/v2/game.atlaspack");

const V3: &[u8] = include_bytes!("fixtures/formats/pack/v3/game.atlaspack");

const V4: &[u8] = include_bytes!("fixtures/formats/pack/v4/game.atlaspack");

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

/// The data of an entry of the fixtures.
fn data(path: &str) -> Vec<u8> {
    match path {
        "scenes/main.atl" => SCENE.to_vec(),
        "textures/rock.tex" => (0..=255).collect(),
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
    for code in 1..=13 {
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

/// While the writer writes version 4, the same input gives the fixture's bytes exactly: the
/// layout did not drift without a version change.
#[test]
fn the_v4_writer_still_writes_the_fixture() {
    if PACK_VERSION != 4 {
        return;
    }
    let mut writer = PackWriter::new(manifest());
    for (path, kind) in V4_ENTRIES {
        writer.add(path, kind, data(path)).unwrap();
    }
    assert_eq!(writer.finish().unwrap(), V4);
}
