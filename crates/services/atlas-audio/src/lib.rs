//! Audio v0 of Atlas ([ADR 0044](../../../../docs/adr/0044-audio-adopt-or-own.md),
//! [audio-system](../../../../docs/design/rendering/audio-system.md)): an own WAV reader, an own
//! mixer with a small bus graph, 3D panning and distance, a real and virtual voice budget, and
//! outputs behind one trait.
//!
//! ```text
//!   WAV bytes ──decode──▶ Clip ─┐                        ┌──▶ NullOutput    (servers, headless)
//!   WAV file ──WavStream────────┼─▶ Mixer ─▶ AudioEngine ┼──▶ OfflineOutput (tests, goldens)
//!   Listener, Emitter ──────────┘   (voices, buses)      └──▶ DeviceOutput  (feature `device`)
//! ```
//!
//! - [`decode`] reads a whole WAV file (16-bit PCM or 32-bit float, mono or stereo);
//!   [`WavStream`] plays a long one a chunk at a time. A damaged file is a coded error
//!   (`ATL-AUDIO-0001`, `0002`), never a panic.
//! - [`Mixer`]: voices with gain and pan (or an [`Emitter`] heard by the [`Listener`]), mixed in
//!   `f32` at the output rate in blocks of 128 frames through the buses effects and music into
//!   master. Changes ramp and starts and stops fade ([`RAMP_MS`], [`FADE_MS`]); a clip at another
//!   rate is resampled once, band-limited, and a voice resamples only for its pitch (see `sinc`).
//! - [`AudioDriver`]: the game thread's handle (AU-P1): commands stamped with their tick and
//!   sample, latest-wins values per tick ([`MixParams`]) and a fence per committed tick, sent
//!   to the audio side through a [`command_ring`] and a [`param_block`]. With the null or
//!   offline output the audio side runs on the caller's thread (a deterministic render); with a
//!   device it runs on its own thread, which never allocates or frees ([`frames_for_tick`]).
//! - [`SoundCommands`]: the sounds a project starts, stops and changes from code (play, stop,
//!   volume, pitch, position, bus), a list written during a tick and applied after it in order,
//!   with a [`SoundHandle`] per play counted from 1.
//! - [`SoundAsset`]: several clips and how a play chooses among them ([`choose`]), with ranges,
//!   a cooldown and a limit of instances; [`SoundBook`] is what a run keeps of its plays, from
//!   simulation facts only: the picks, the limits and when each sound ends.
//!
//! - [`SoundSettings`]: the import settings of a sound, applied once when it is cooked;
//!   [`CodedStream`] plays a QOA or Ogg Vorbis file from memory as it decodes it.
//!
//! The simulation never reads audio: a run plays its sounds after each tick and nothing flows
//! back (audio-system section 10).

mod adpcm;
mod at_rate;
mod clip;
mod command_ring;
mod commands;
mod decoder;
#[cfg(feature = "device")]
mod device;
mod engine;
pub mod errors;
mod mixer;
mod output;
mod params;
mod qoa;
mod ramp;
#[cfg(any(feature = "device", test))]
mod reopen;
mod ring;
mod sinc;
mod sound_asset;
mod sound_book;
mod sound_pick;
mod sound_settings;
mod spatial;
mod stream;
mod thread;
mod voice;
#[cfg(feature = "vorbis")]
mod vorbis;
mod wav;

#[cfg(test)]
mod codec_tests;
#[cfg(test)]
mod commands_tests;
#[cfg(test)]
mod loop_tests;
#[cfg(test)]
mod mixer_tests;
#[cfg(test)]
mod qoa_tests;
#[cfg(test)]
mod quality_tests;
#[cfg(test)]
mod render_tests;
#[cfg(test)]
mod sound_asset_tests;
#[cfg(test)]
mod sound_book_tests;
#[cfg(test)]
mod sound_settings_tests;
#[cfg(test)]
mod spatial_tests;
#[cfg(test)]
mod thread_tests;
#[cfg(all(test, feature = "vorbis"))]
mod vorbis_tests;
#[cfg(test)]
mod wav_tests;

pub use atlas_core::Result;
pub use clip::{Clip, MAX_RATE, MIN_RATE};
pub use command_ring::{command_ring, RingReceiver, RingSender};
pub use commands::{SoundCommand, SoundCommands, SoundHandle, SoundPlay, DEFAULT_RANGE};
pub use decoder::{
    decode, decode_with_limit, open_decoder, Decoder, SoundFormat, MAX_DECODE_FRAMES,
};
#[cfg(feature = "device")]
pub use device::DeviceOutput;
pub use engine::{
    frames_for_tick, AudioDriver, AudioEngine, DriverConfig, EngineStats, COMMAND_RING,
};
pub use mixer::{
    Bus, MixStats, Mixer, MixerConfig, PlayParams, Sound, VoiceId, BLOCK_FRAMES, MAX_PITCH,
};
pub use output::{AudioOutput, NullOutput, OfflineOutput};
pub use params::{param_block, MixParams, ParamReader, ParamWriter, VoiceParams};
pub use qoa::{encode_qoa, QoaDecoder, QOA_VERSION};
pub use ramp::{FADE_MS, RAMP_MS};
#[cfg(feature = "device")]
pub use reopen::TARGET_MS;
pub use ring::SampleRing;
pub use sound_asset::{
    bad_asset, PickMode, SoundAsset, SoundClip, Span, StealRule, ASSET_SUFFIX, MAX_CLIPS,
    MAX_COOLDOWN_MS, MAX_DELAY_MS, MAX_GAIN, MAX_INSTANCES, MIN_ASSET_PITCH,
};
pub use sound_book::{
    voice_pitch, AssetMemory, ClipTime, Owner, SoundBook, SoundStart, Started, Verdict,
    MIN_DISTANCE,
};
pub use sound_pick::{choose, Layer, PickState};
pub use sound_settings::{
    LoadType, SoundSettings, StoredAs, AUTO_DECODED_BYTES, MAX_GAIN_DB, MAX_SETTING_SECONDS,
    MIN_GAIN_DB,
};
pub use spatial::{attenuation, balance_gains, pan_gains, spatial_pan, Emitter, Listener};
pub use stream::{CodedStream, ReadSeek, WavStream};
pub use thread::{LEAD_MS, LOW_MS, TIME_BUCKETS};
#[cfg(feature = "vorbis")]
pub use vorbis::VorbisDecoder;
pub use wav::{encode_wav16, read_info, SampleFormat, WavDecoder, WavInfo};
