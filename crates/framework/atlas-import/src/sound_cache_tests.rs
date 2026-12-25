//! The cooked sound kept in a cache (L-import-15): the same bytes cold, warm and damaged, another
//! entry for another file or setting, and nothing kept of a sound that does not cook.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::collections::BTreeMap;
use std::sync::Mutex;

use atlas_assets::encode_sound_product;
use atlas_audio::{encode_qoa, encode_wav16, Clip};
use atlas_core::fuzz::mutations;
use atlas_history::Hash;

use crate::sound::{sound_of, sound_settings_of};
use crate::sound_cache::{cooked_product, sound_key, sound_key_in, SoundCache, SOUND_COOK_VERSION};

const SWEEP: &[u8] = include_bytes!("../tests/data/sweep_mono.ogg");
const NAME: &str = "sounds/tone.wav";

/// A cache in memory.
#[derive(Debug, Default)]
struct Memory(Mutex<BTreeMap<Hash, Vec<u8>>>);

impl Memory {
    fn len(&self) -> usize {
        self.0.lock().unwrap().len()
    }
}

impl SoundCache for Memory {
    fn get(&self, key: &Hash) -> Option<Vec<u8>> {
        self.0.lock().unwrap().get(key).cloned()
    }

    fn put(&self, key: &Hash, bytes: &[u8]) {
        self.0.lock().unwrap().insert(*key, bytes.to_vec());
    }
}

fn wav(frames: usize) -> Vec<u8> {
    let samples = (0..frames).map(|n| (n % 100) as f32 / 200.0).collect();
    encode_wav16(&Clip::new(48_000, 1, samples).unwrap())
}

fn settings(text: &str) -> String {
    format!("//! atlas import 1\n{{ sound: {{ {text} }} }}\n")
}

fn cook(bytes: &[u8], text: Option<&str>, cache: &Memory) -> Vec<u8> {
    encode_sound_product(&cooked_product(NAME, bytes, text, Some(cache)).unwrap())
}

#[test]
fn a_warm_cache_gives_the_same_bytes() {
    let qoa = encode_qoa(&Clip::new(48_000, 1, vec![0.25; 6_000]).unwrap()).unwrap();
    for bytes in [wav(6_000), qoa, SWEEP.to_vec()] {
        for text in [
            "",
            "gain_db: -6.0, load: \"streamed\"",
            "loop: [10, 2000], encoding: \"pcm16\"",
            "load: \"compressed\", force_mono: true",
        ] {
            let text = settings(text);
            let plain = sound_of(NAME, &bytes, Some(&text)).unwrap().product();
            let plain = encode_sound_product(&plain);
            let uncached = cooked_product(NAME, &bytes, Some(&text), None).unwrap();
            assert!(encode_sound_product(&uncached) == plain, "no cache, {text}");
            let cache = Memory::default();
            assert!(cook(&bytes, Some(&text), &cache) == plain, "cold, {text}");
            let kept = cache.0.lock().unwrap().clone();
            assert_eq!(kept.len(), 1);
            assert!(cook(&bytes, Some(&text), &cache) == plain, "warm, {text}");
            assert!(
                *cache.0.lock().unwrap() == kept,
                "the entry is kept as it is"
            );
        }
    }
}

#[test]
fn a_warm_cache_is_read() {
    // The entry of another sound under its own key cannot be told from a cooked one, so what
    // comes back shows whether the cache was read.
    let (bytes, other) = (wav(6_000), wav(500));
    let text = settings("gain_db: -6.0");
    let cache = Memory::default();
    cook(&bytes, Some(&text), &cache);
    let key = sound_key(&bytes, &sound_settings_of(NAME, Some(&text)).unwrap()).unwrap();
    let product = encode_sound_product(&sound_of(NAME, &other, None).unwrap().product());
    let mut entry = key.as_bytes().to_vec();
    entry.extend_from_slice(&product);
    cache.put(&key, &entry);
    assert_eq!(cook(&bytes, Some(&text), &cache), product);
}

#[test]
fn a_changed_setting_or_file_cooks_again() {
    let cache = Memory::default();
    let mut found = vec![cook(&wav(6_000), None, &cache)];
    for text in [
        "gain_db: -6.0",
        "gain_db: -6.0000001",
        "trim: [0.01, 0.05]",
        "fade_in: 0.01",
        "fade_out: 0.01",
        "loop: [10, 2000]",
        "load: \"compressed\"",
        "encoding: \"pcm16\"",
    ] {
        found.push(cook(&wav(6_000), Some(&settings(text)), &cache));
        assert_eq!(cache.len(), found.len(), "{text}");
    }
    let sound = sound_of(NAME, &wav(6_001), None).unwrap().product();
    assert_eq!(
        cook(&wav(6_001), None, &cache),
        encode_sound_product(&sound)
    );
    assert_eq!(cache.len(), found.len() + 1);
    // What does not change the settings finds the entry: no document, an empty block, a default
    // value, another name of the file.
    let before = cache.len();
    for text in ["", "gain_db: 0.0", "load: \"auto\""] {
        assert_eq!(cook(&wav(6_000), Some(&settings(text)), &cache), found[0]);
    }
    cooked_product("sounds/copy.wav", &wav(6_000), None, Some(&cache)).unwrap();
    assert_eq!(cache.len(), before);
}

#[test]
fn a_damaged_entry_is_cooked_again() {
    let bytes = wav(600);
    let cache = Memory::default();
    let plain = cook(&bytes, None, &cache);
    let (key, entry) = cache
        .0
        .lock()
        .unwrap()
        .first_key_value()
        .map(|(k, v)| (*k, v.clone()))
        .unwrap();
    let other = {
        let other = Memory::default();
        cook(&wav(700), None, &other);
        let map = other.0.lock().unwrap();
        map.values().next().unwrap().clone()
    };
    let mut damaged = vec![
        Vec::new(),
        entry[..31].to_vec(),
        entry[..32].to_vec(),
        other,
    ];
    for n in 0..entry.len() {
        if n < 120 || n % 97 == 0 {
            damaged.push(entry[..n].to_vec());
        }
    }
    damaged.push([entry.as_slice(), &[0]].concat());
    for entry in damaged {
        cache.put(&key, &entry);
        assert!(cook(&bytes, None, &cache) == plain, "{} bytes", entry.len());
        assert!(cache.get(&key).unwrap() != entry, "it is kept again");
    }
    // Any entry gives a sound, never an error: the store of the cache is what finds a changed byte
    // of the samples.
    for entry in mutations(&entry, 400) {
        cache.put(&key, &entry);
        cooked_product(NAME, &bytes, None, Some(&cache)).unwrap();
    }
}

#[test]
fn a_sound_that_does_not_cook_is_not_kept_and_says_the_same() {
    let cache = Memory::default();
    for (bytes, text) in [
        (wav(600), "trim: [0.0, 9.0]"),
        (wav(600), "gain_db: 99.0"),
        (wav(600), "encoding: \"vorbis_kept\""),
        (b"not a sound".to_vec(), ""),
    ] {
        let text = settings(text);
        let plain = sound_of(NAME, &bytes, Some(&text)).unwrap_err().to_string();
        for _ in 0..2 {
            let error = cooked_product(NAME, &bytes, Some(&text), Some(&cache)).unwrap_err();
            assert_eq!(error.to_string(), plain);
        }
        assert_eq!(cache.len(), 0, "{text}");
    }
}

/// What the cook makes of these sounds. When a codec or the importer makes other bytes, raise
/// `SOUND_COOK_VERSION` with the new hashes, so the entries of an older engine are not read. The
/// Vorbis decoder works in floats, so its hash is the one of one architecture.
#[cfg(target_arch = "x86_64")]
#[test]
fn the_version_of_the_cook_goes_with_its_bytes() {
    let text = settings("gain_db: -6.0, fade_out: 0.01");
    let hash = |bytes: &[u8], text: Option<&str>| {
        let product = sound_of(NAME, bytes, text).unwrap().product();
        Hash::of(&encode_sound_product(&product)).to_string()[..16].to_owned()
    };
    let found = [
        hash(&wav(6_000), None),
        hash(&wav(6_000), Some(&text)),
        hash(SWEEP, None),
    ];
    assert_eq!(
        (SOUND_COOK_VERSION, found),
        (
            1,
            ["fdb9de3a4413bc84", "f46f6ad542116d44", "3653e10e92d3e8b2"].map(str::to_owned)
        )
    );
}

#[test]
fn a_changed_version_is_another_key() {
    let settings = atlas_audio::SoundSettings::default();
    let key = |versions| sound_key_in(versions, b"sound", &settings).unwrap();
    let now = [SOUND_COOK_VERSION, atlas_assets::SOUND_PRODUCT_VERSION];
    assert_eq!(key(now), sound_key(b"sound", &settings).unwrap());
    let other = [[now[0] + 1, now[1]], [now[0], now[1] + 1]].map(key);
    assert!(other[0] != key(now) && other[1] != key(now) && other[0] != other[1]);
}
