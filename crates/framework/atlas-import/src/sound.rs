//! The sound importer (AU-P3): WAV (PCM, float, IMA ADPCM), QOA and Ogg Vorbis in, through the
//! own decoders of `atlas-audio`, with the `sound` block of the settings document applied to the
//! samples once (AU-P5b).
//!
//! An effect is decoded once here and cooked to QOA (default) or 16-bit PCM, both decoded with
//! integer arithmetic only, so a replay mixes the same samples on every machine whatever decoder
//! the source needed. A Vorbis sound longer than [`SoundImporter::stream_above_seconds`] (music,
//! long voice) is kept as it is and decoded at run time, and so is the file of a streamed sound
//! whose samples no setting changes.

use atlas_assets::SoundProduct;
use atlas_audio::errors::BAD_SOUND_SETTINGS;
use atlas_audio::{
    decode, encode_qoa, encode_wav16, Clip, LoadType, SoundFormat, SoundSettings, StoredAs,
};
use atlas_core::{err, AtlasError, Result};
use atlas_history::Hash;

use crate::errors::DAMAGED_SOUND;
use crate::importer::{Imported, Importer};
use crate::settings::ImportSettings;

/// Versions the content hash of a sound; change it when the cooked layout changes.
const HASH_TAG: &[u8] = b"atlas.sound.v2"; // fixed: versions the content hash
/// Vorbis sounds longer than this many seconds stay Vorbis by default.
const STREAM_ABOVE_SECONDS: f64 = 10.0; // fixed: music and long voice; `encoding` and `load` choose for one sound

/// How a sound is stored after import.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SoundEncoding {
    /// A 16-bit PCM WAV file (lossless for 8 and 16-bit sources).
    Pcm16,
    /// A QOA file: about 3.2 bits a sample, decoded with integers only.
    Qoa,
    /// The source Ogg Vorbis file, decoded at run time.
    Vorbis,
    /// The source WAV or QOA file of a streamed sound.
    Source,
}

/// The cooked form of an effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum SoundCook {
    /// QOA: small, lossy, the same samples everywhere.
    #[default]
    Qoa,
    /// 16-bit PCM: four times larger, lossless for 16-bit sources.
    Pcm16,
}

/// An imported sound: the bytes of a WAV, QOA or Ogg Vorbis file that `atlas_audio::decode`
/// reads, and what they hold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SoundAsset {
    /// Frames per second.
    pub rate: u32,
    /// Samples per frame: 1 or 2.
    pub channels: u16,
    /// Frames.
    pub frames: u64,
    /// How `data` is encoded.
    pub encoding: SoundEncoding,
    /// How a run holds it; never [`LoadType::Auto`].
    pub load: LoadType,
    /// The frames a looping play repeats, the last one not included.
    pub loop_points: Option<[u64; 2]>,
    /// The cooked (or kept) file.
    pub data: Vec<u8>,
    /// Hash of the encoding, the load type, the loop and the data.
    pub content_hash: Hash,
}

impl SoundAsset {
    /// The product a pack holds of it.
    #[must_use]
    pub fn product(&self) -> SoundProduct {
        SoundProduct {
            rate: self.rate,
            channels: self.channels,
            frames: self.frames,
            load: self.load,
            loop_points: self.loop_points,
            data: self.data.clone(),
        }
    }

    fn hash(&self) -> Hash {
        let mut input = Vec::with_capacity(HASH_TAG.len() + 32 + self.data.len());
        input.extend_from_slice(HASH_TAG);
        input.push(match self.encoding {
            SoundEncoding::Pcm16 => 0,
            SoundEncoding::Qoa => 1,
            SoundEncoding::Vorbis => 2,
            SoundEncoding::Source => 3,
        });
        input.push(match self.load {
            LoadType::Auto | LoadType::Decoded => 0,
            LoadType::Compressed => 1,
            LoadType::Streamed => 2,
        });
        input.push(u8::from(self.loop_points.is_some()));
        for frame in self.loop_points.into_iter().flatten() {
            input.extend_from_slice(&frame.to_le_bytes());
        }
        input.extend_from_slice(&self.data);
        Hash::of(&input)
    }
}

/// The sound importer: cooks effects, keeps long Vorbis music.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SoundImporter {
    /// The cooked form of an effect.
    pub cook: SoundCook,
    /// A Vorbis sound longer than this (in seconds) is kept as Vorbis and decoded at run time.
    pub stream_above_seconds: f64,
}

impl Default for SoundImporter {
    fn default() -> Self {
        Self {
            cook: SoundCook::Qoa,
            stream_above_seconds: STREAM_ABOVE_SECONDS,
        }
    }
}

fn damaged(error: &AtlasError) -> AtlasError {
    err!(DAMAGED_SOUND, reason = error)
}

/// The extensions of the sound files.
const EXTENSIONS: &[&str] = &["wav", "qoa", "ogg"]; // fixed: the formats of atlas-audio

/// Whether the file `path` is a sound by its extension, in either case.
#[must_use]
pub fn is_sound(path: &str) -> bool {
    let extension = path.rsplit_once('.').map_or("", |(_, e)| e);
    EXTENSIONS.iter().any(|e| e.eq_ignore_ascii_case(extension))
}

impl Importer for SoundImporter {
    fn id(&self) -> &'static str {
        "atlas.sound"
    }

    fn extensions(&self) -> &'static [&'static str] {
        EXTENSIONS
    }

    fn import(&self, bytes: &[u8], settings: &ImportSettings) -> Result<Imported> {
        let clip = decode("(import)", bytes).map_err(|e| damaged(&e))?;
        self.cook("(import)", bytes, &clip, &settings.sound)
            .map(Imported::Sound)
    }
}

impl SoundImporter {
    /// The sound of the file `bytes`, decoded as `clip` and named `name` in the errors, with its
    /// `settings`.
    fn cook(
        &self,
        name: &str,
        bytes: &[u8],
        clip: &Clip,
        settings: &SoundSettings,
    ) -> Result<SoundAsset> {
        let load = settings.load_of(bytes.len() as u64);
        let seconds = clip.frames() as f64 / f64::from(clip.rate());
        let vorbis = SoundFormat::detect(bytes) == Some(SoundFormat::OggVorbis);
        let same = !settings.changes_samples();
        let kept = match settings.encoding {
            StoredAs::Auto => {
                let long = vorbis && seconds > self.stream_above_seconds;
                same && (long || load == LoadType::Streamed)
            }
            StoredAs::VorbisKept if !vorbis => {
                let reason = "vorbis_kept is for an Ogg Vorbis file";
                return Err(err!(BAD_SOUND_SETTINGS, name = name, reason = reason));
            }
            StoredAs::VorbisKept if !same => {
                let reason = "vorbis_kept keeps the samples, and another setting changes them";
                return Err(err!(BAD_SOUND_SETTINGS, name = name, reason = reason));
            }
            StoredAs::VorbisKept => true,
            StoredAs::Qoa | StoredAs::Pcm16 => false,
        };
        let cooked = settings.apply(name, clip)?;
        let cook = match settings.encoding {
            StoredAs::Qoa => SoundCook::Qoa,
            StoredAs::Pcm16 => SoundCook::Pcm16,
            StoredAs::Auto | StoredAs::VorbisKept => self.cook,
        };
        let (encoding, data) = match (kept, cook) {
            (true, _) if vorbis => (SoundEncoding::Vorbis, bytes.to_vec()),
            (true, _) => (SoundEncoding::Source, bytes.to_vec()),
            (false, SoundCook::Qoa) => {
                let qoa = encode_qoa(&cooked).map_err(|e| damaged(&e))?;
                (SoundEncoding::Qoa, qoa)
            }
            (false, SoundCook::Pcm16) => (SoundEncoding::Pcm16, encode_wav16(&cooked)),
        };
        let mut asset = SoundAsset {
            rate: cooked.rate(),
            channels: cooked.channels(),
            frames: cooked.frames(),
            encoding,
            load,
            loop_points: cooked.loop_points(),
            data,
            content_hash: Hash::of(&[]),
        };
        asset.content_hash = asset.hash();
        Ok(asset)
    }
}

/// The settings of the sound file `name` in the text of its settings document (`None` for a file
/// without one, which has the defaults).
///
/// # Errors
/// As [`ImportSettings::parse`].
pub fn sound_settings_of(name: &str, text: Option<&str>) -> Result<SoundSettings> {
    let Some(text) = text else {
        return Ok(SoundSettings::default());
    };
    ImportSettings::parse(&format!("{name}.atl"), text).map(|settings| settings.sound)
}

/// The sound file `name` with the content `bytes`, cooked with the settings in `text` as an export
/// cooks it.
///
/// # Errors
/// As [`sound_settings_of`]; the errors of the decoders (`ATL-AUDIO-*`) for a damaged file and
/// `ATL-AUDIO-0014` for settings that do not fit it.
pub fn sound_of(name: &str, bytes: &[u8], text: Option<&str>) -> Result<SoundAsset> {
    let settings = sound_settings_of(name, text)?;
    let clip = decode(name, bytes)?;
    SoundImporter::default().cook(name, bytes, &clip, &settings)
}
