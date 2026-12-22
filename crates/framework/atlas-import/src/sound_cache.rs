//! The cooked sound of a file, kept in a cache (L-import-15): a folder run and an export cook the
//! same product, so the first of them keeps it for the other.
//!
//! The key is the hash of the file and its resolved settings with the versions of the cook and of
//! the product, never a path or a time. An entry is the key and then the product's bytes, so an
//! entry found under another key is no hit; one that does not read as a product is cooked again.
//! A sound that does not cook is never kept.

use atlas_assets::{
    decode_sound_product, encode_sound_product, SoundProduct, SOUND_PRODUCT_VERSION,
};
use atlas_audio::SoundSettings;
use atlas_core::Result;
use atlas_history::Hash;

use crate::settings::ImportSettings;
use crate::sound::{sound_of, sound_settings_of};

/// The version of what the codecs and the importer make of a sound; raised when the bytes change
/// (`the_version_of_the_cook_goes_with_its_bytes` compares them).
pub(crate) const SOUND_COOK_VERSION: u32 = 1; // fixed: part of the key of a cooked sound
/// Tells the keys of cooked sounds from other hashes.
const KEY_TAG: &[u8] = b"atlas.cooked-sound.v1\0"; // fixed: the domain tag of the key layout

/// Where cooked sounds are kept. A cache never fails: an entry that cannot be read is not there,
/// and one that cannot be written is not kept.
pub trait SoundCache: std::fmt::Debug + Send + Sync {
    /// The entry kept under `key`, whole and unchanged.
    fn get(&self, key: &Hash) -> Option<Vec<u8>>;

    /// Keeps `entry` under `key`.
    fn put(&self, key: &Hash, entry: &[u8]);
}

/// The versions of a cooked sound: of the cook and of the product.
const VERSIONS: [u32; 2] = [SOUND_COOK_VERSION, SOUND_PRODUCT_VERSION]; // fixed: part of the key

/// The key of the cooked sound of the file `bytes` with `settings`, made in `versions`.
///
/// # Errors
/// `ATL-IMPORT-0005` for settings that are not valid.
pub(crate) fn sound_key_in(
    versions: [u32; 2],
    bytes: &[u8],
    settings: &SoundSettings,
) -> Result<Hash> {
    let settings = ImportSettings {
        sound: settings.clone(),
        ..ImportSettings::default()
    };
    let mut input = KEY_TAG.to_vec();
    for version in versions {
        input.extend_from_slice(&version.to_le_bytes());
    }
    input.extend_from_slice(Hash::of(bytes).as_bytes());
    input.extend_from_slice(settings.to_text()?.as_bytes());
    Ok(Hash::of(&input))
}

/// The key of the cooked sound of the file `bytes` with `settings`.
///
/// # Errors
/// As [`sound_key_in`].
pub(crate) fn sound_key(bytes: &[u8], settings: &SoundSettings) -> Result<Hash> {
    sound_key_in(VERSIONS, bytes, settings)
}

/// The product of the sound file `bytes` with the settings document `text`, read from `cache` or
/// cooked and kept there. `name` is for messages.
///
/// # Errors
/// As [`sound_of`]; never an error of the cache.
pub fn cooked_product(
    name: &str,
    bytes: &[u8],
    text: Option<&str>,
    cache: Option<&dyn SoundCache>,
) -> Result<SoundProduct> {
    let Some(cache) = cache else {
        return Ok(sound_of(name, bytes, text)?.product());
    };
    let key = sound_key(bytes, &sound_settings_of(name, text)?)?;
    let kept = cache.get(&key);
    let kept = kept
        .as_deref()
        .and_then(|entry| entry.strip_prefix(key.as_bytes()))
        .and_then(|product| decode_sound_product(name, product).ok());
    if let Some(product) = kept {
        return Ok(product);
    }
    let product = sound_of(name, bytes, text)?.product();
    let mut entry = key.as_bytes().to_vec();
    entry.extend_from_slice(&encode_sound_product(&product));
    cache.put(&key, &entry);
    Ok(product)
}
