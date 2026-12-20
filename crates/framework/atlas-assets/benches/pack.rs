//! Cost of opening a pack and of decoding its blocks (EXP-I): the same entries written stored
//! and in blocks. With `ATLAS_PACK_BENCH=<file>` the entries are those of that pack (an exported
//! `.atlaspack` of any version this build reads); otherwise a made pack of text and numbers. The
//! sizes are printed once before the timings.

#![expect(
    clippy::unwrap_used,
    reason = "a benchmark that cannot set up its input has nothing to measure"
)]

use std::sync::{Arc, OnceLock};

use atlas_assets::codec::decode;
use atlas_assets::{Codec, EntryKind, Pack, PackManifest, PackReader, PackWriter};
use divan::counter::BytesCount;
use divan::Bencher;

fn main() {
    let packs = packs();
    eprintln!(
        "pack: stored {} bytes, in blocks {} bytes ({:.1} percent smaller)",
        packs.stored.len(),
        packs.blocks.len(),
        100.0 * (1.0 - packs.blocks.len() as f64 / packs.stored.len() as f64)
    );
    let reader = PackReader::open("bench", &packs.blocks).unwrap();
    let mut kinds: Vec<(String, u64, u64)> = Vec::new();
    for entry in reader.entries() {
        let name = format!("{:?}", entry.kind);
        match kinds.iter_mut().find(|(kind, _, _)| *kind == name) {
            Some(row) => {
                row.1 += entry.size;
                row.2 += entry.stored;
            }
            None => kinds.push((name, entry.size, entry.stored)),
        }
    }
    for (kind, size, stored) in kinds {
        eprintln!("pack: {kind} {size} bytes, {stored} in the pack");
    }
    divan::main();
}

/// The same entries in a stored pack and in a pack in blocks.
struct Packs {
    stored: Vec<u8>,
    blocks: Vec<u8>,
}

fn manifest() -> PackManifest {
    PackManifest {
        engine_version: "0.1.0".to_owned(),
        entry_scene: "scenes/main.atl".to_owned(),
        seed: 1,
        tick_rate: 60,
        features: Vec::new(),
    }
}

/// The entries of the pack named by `ATLAS_PACK_BENCH`, or made ones.
fn entries() -> (PackManifest, Vec<(String, EntryKind, Vec<u8>)>) {
    if let Some(file) = std::env::var_os("ATLAS_PACK_BENCH") {
        let bytes = std::fs::read(file).unwrap();
        let reader = PackReader::open("bench", &bytes).unwrap();
        let entries = reader
            .entries()
            .filter(|entry| entry.path != "manifest.atl")
            .map(|entry| {
                let data = reader.entry(&entry.path).unwrap().to_vec();
                (entry.path.clone(), entry.kind, data)
            })
            .collect();
        return (reader.manifest().clone(), entries);
    }
    let mut entries = vec![(
        "scenes/main.atl".to_owned(),
        EntryKind::Scene,
        b"{}".to_vec(),
    )];
    for n in 0..8_u32 {
        let text: Vec<u8> = (0..4000_u32)
            .flat_map(|i| {
                format!(
                    "{{ id: \"ent_{i:05}\", position: [{}.5, 0.0, {}] }}\n",
                    i % 97,
                    n
                )
                .into_bytes()
            })
            .collect();
        entries.push((format!("scenes/s{n}.atl"), EntryKind::Scene, text));
        let numbers: Vec<u8> = (0..60_000_u32)
            .flat_map(|i| ((i % 300) as f32 * 0.25).to_le_bytes())
            .collect();
        entries.push((format!("models/m{n}.model"), EntryKind::Model, numbers));
    }
    (manifest(), entries)
}

fn packs() -> &'static Packs {
    static PACKS: OnceLock<Packs> = OnceLock::new();
    PACKS.get_or_init(|| {
        let (manifest, entries) = entries();
        let write = |writer: PackWriter| {
            let mut writer = writer;
            for (path, kind, data) in &entries {
                writer.add(path, *kind, data.clone()).unwrap();
            }
            writer.finish().unwrap()
        };
        Packs {
            stored: write(PackWriter::new(manifest.clone()).store_only()),
            blocks: write(PackWriter::new(manifest)),
        }
    })
}

/// Opening with every entry checked (before EXP-I a run opened this way).
#[divan::bench(args = ["stored", "blocks"])]
fn open_checked(bencher: Bencher<'_, '_>, which: &str) {
    let bytes = pick(which);
    bencher.bench(|| PackReader::open("bench", bytes).unwrap().entries().count());
}

/// Opening as a run does: the layout, the table and the manifest.
#[divan::bench(args = ["stored", "blocks"])]
fn open_lazy(bencher: Bencher<'_, '_>, which: &str) {
    let bytes: Arc<[u8]> = pick(which).into();
    bencher.bench(|| {
        Pack::open("bench", Arc::clone(&bytes))
            .unwrap()
            .entries()
            .count()
    });
}

/// Every entry read once after a lazy opening (decoded and hashed).
#[divan::bench(args = ["stored", "blocks"])]
fn open_lazy_and_read_all(bencher: Bencher<'_, '_>, which: &str) {
    let bytes: Arc<[u8]> = pick(which).into();
    bencher.bench(|| {
        let pack = Pack::open("bench", Arc::clone(&bytes)).unwrap();
        let paths: Vec<String> = pack.entries().map(|e| e.path.clone()).collect();
        paths
            .iter()
            .map(|path| pack.read(path).unwrap().unwrap().len())
            .sum::<usize>()
    });
}

/// Decoding every entry in blocks on one thread, counted in decoded bytes.
#[divan::bench]
fn decode_blocks(bencher: Bencher<'_, '_>) {
    let bytes = &packs().blocks;
    let reader = PackReader::open("bench", bytes).unwrap();
    let bodies: Vec<(&[u8], u64)> = reader
        .entries()
        .filter(|entry| entry.codec == Codec::Blocks)
        .map(|entry| {
            let start = usize::try_from(entry.offset).unwrap();
            let stop = start + usize::try_from(entry.stored).unwrap();
            (&bytes[start..stop], entry.size)
        })
        .collect();
    let total: u64 = bodies.iter().map(|(_, size)| size).sum();
    bencher.counter(BytesCount::new(total)).bench(|| {
        bodies
            .iter()
            .map(|(body, size)| decode(body, *size).unwrap().len())
            .sum::<usize>()
    });
}

/// Writing the pack in blocks, counted in bytes of data.
#[divan::bench]
fn write_blocks(bencher: Bencher<'_, '_>) {
    let (manifest, entries) = entries();
    let total: usize = entries.iter().map(|(_, _, data)| data.len()).sum();
    bencher.counter(BytesCount::new(total)).bench(|| {
        let mut writer = PackWriter::new(manifest.clone());
        for (path, kind, data) in &entries {
            writer.add(path, *kind, data.clone()).unwrap();
        }
        writer.finish().unwrap().len()
    });
}

fn pick(which: &str) -> &'static [u8] {
    if which == "stored" {
        &packs().stored
    } else {
        &packs().blocks
    }
}
