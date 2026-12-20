//! The sounds of a run's project (feature `audio`): plain sound files and sound assets
//! (`.atl`, AU-P5a), read when the scene names them or code first plays them, checked whole and
//! kept.
//!
//! What a run plays of a file is the file with its import settings (AU-P5b): an export cooks it
//! into the pack, and a folder run cooks it the same way when it loads it, so both play the same
//! samples and have the same frames. A folder run leaves one kind of file where it is: a streamed
//! WAV file whose samples no setting changes is read by each voice. A pack of an older engine has
//! the source files; those are played as they are (up to 1 MiB decoded, a larger one read by each
//! voice).

use std::collections::BTreeMap;
#[cfg(feature = "live-reload")]
use std::collections::BTreeSet;
use std::io::Cursor;
use std::path::{Component, Path};
use std::sync::Arc;

use atlas_assets::errors::NOT_PACKED;
use atlas_assets::{decode_sound_product, product_path, sound_asset_of, EntryKind, SoundProduct};
use atlas_audio::errors::{BAD_SOUND_PATH, SOUND_IO};
use atlas_audio::{
    bad_asset, decode, read_info, Clip, ClipTime, CodedStream, LoadType, SampleFormat, Sound,
    SoundAsset, StoredAs, WavInfo, WavStream, ASSET_SUFFIX, AUTO_DECODED_BYTES,
};
use atlas_core::{err, AtlasError, Result};
use atlas_import::{cooked_product, sound_settings_of};

use crate::content::ContentSource;

/// A sound that is ready to play: its asset (of one clip for a plain file) and the length of
/// each clip.
#[derive(Debug)]
pub(crate) struct LoadedSound {
    pub(crate) asset: SoundAsset,
    pub(crate) times: Vec<ClipTime>,
}

/// Where a voice reads the frames of a file.
pub(crate) enum Kept {
    /// Its samples.
    Clip(Arc<Clip>),
    /// The stored file, decoded while it plays.
    Coded(Arc<[u8]>),
    /// The stored WAV file, read while it plays.
    Wav(Arc<[u8]>),
    /// The project's own WAV file.
    File,
}

/// A sound file that is ready to play.
pub(crate) struct SoundFile {
    time: ClipTime,
    loop_points: Option<[u64; 2]>,
    pub(crate) kept: Kept,
}

#[cfg(feature = "live-reload")]
/// What a reload changes: files, and the asset of a sound when the asset is what changed.
pub(crate) struct SoundReload {
    files: Vec<(String, SoundFile)>,
    asset: Option<(String, SoundAsset)>,
}

/// A file given instead of the one in the source: its path and its content (`None` for a file that
/// is not there).
pub(crate) type Given<'a> = (&'a str, Option<&'a [u8]>);

/// Cooks a sound file of a project folder ([`cook_file`]); only [`Imports::of`](crate::Imports::of)
/// names it, so a run of a pack links no sound importer.
pub(crate) type CookSound =
    fn(&dyn ContentSource, &str, Option<Given<'_>>) -> Result<SoundFile>;

/// The sounds read so far.
pub(crate) struct SoundFiles {
    /// The project's files.
    source: Arc<dyn ContentSource>,
    /// The files, by their path in the project.
    files: BTreeMap<String, SoundFile>,
    /// The sounds, by the name a play gives.
    sounds: BTreeMap<String, Arc<LoadedSound>>,
}

/// Refuses a project's sound path that leaves the project.
fn check_sound_path(sound: &str) -> Result<()> {
    let path = Path::new(sound);
    let inside = !sound.is_empty() && path.components().all(|c| matches!(c, Component::Normal(_)));
    if !inside {
        return Err(err!(BAD_SOUND_PATH, path = sound));
    }
    Ok(())
}

/// Whether a voice can read a WAV file a chunk at a time.
fn streams(info: &WavInfo) -> bool {
    info.format != SampleFormat::ImaAdpcm
}

/// The settings document of the sound file `sound`.
fn settings_path(sound: &str) -> String {
    format!("{sound}{ASSET_SUFFIX}")
}

/// The sound file `sound` of `source` as a run plays it, `given` in place of one of its files.
pub(crate) fn read_file(
    source: &dyn ContentSource,
    sound: &str,
    given: Option<Given<'_>>,
) -> Result<SoundFile> {
    check_sound_path(sound)?;
    if let Some(imports) = source.imports() {
        return (imports.sound)(source, sound, given);
    }
    let entry = product_path(sound, EntryKind::CookedSound).unwrap_or_default();
    match source.read(&entry) {
        Ok(bytes) => hold(sound, decode_sound_product(&entry, &bytes)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => read_as_it_is(source, sound),
        Err(e) => Err(err!(SOUND_IO, path = sound, reason = e)),
    }
}

/// [`read_file`] of a project folder: the file cooked with its settings, as an export does.
pub(crate) fn cook_file(
    source: &dyn ContentSource,
    sound: &str,
    given: Option<Given<'_>>,
) -> Result<SoundFile> {
    let failed = |e: std::io::Error| err!(SOUND_IO, path = sound, reason = e);
    let read = |path: &str| match given {
        Some((of, bytes)) if of == path => bytes
            .map(<[u8]>::to_vec)
            .ok_or_else(|| std::io::ErrorKind::NotFound.into()),
        _ => source.read(path),
    };
    let document = settings_path(sound);
    let text = match read(&document) {
        Ok(bytes) => Some(String::from_utf8(bytes).map_err(|_| {
            let reason = format!("{document} is not UTF-8");
            err!(SOUND_IO, path = sound, reason = reason)
        })?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(failed(e)),
    };
    let settings = sound_settings_of(sound, text.as_deref())?;
    let size = match given {
        Some((of, Some(bytes))) if of == sound => bytes.len() as u64,
        _ => source.size(sound).map_err(failed)?,
    };
    let streamed = settings.load_of(size) == LoadType::Streamed;
    if streamed && settings.encoding == StoredAs::Auto && !settings.changes_samples() {
        let mut reader = source.open(sound).map_err(failed)?;
        if let Some(info) = read_info(sound, &mut reader).ok().filter(streams) {
            return Ok(SoundFile {
                time: time_of(&info),
                loop_points: settings.loop_in(sound, info.rate, info.frames)?,
                kept: Kept::File,
            });
        }
    }
    let bytes = read(sound).map_err(failed)?;
    let product = cooked_product(sound, &bytes, text.as_deref(), source.sounds())?;
    hold(sound, product)
}

/// The error of reading `path` of `source` for the sound `sound`: a file a pack does not hold is
/// `ATL-PACK-0014`, which names the setting that packs it (L-assets-16); any other failure is
/// `ATL-AUDIO-0007`.
fn read_failed(source: &dyn ContentSource, sound: &str, error: &std::io::Error) -> AtlasError {
    if source.folder().is_none() && error.kind() == std::io::ErrorKind::NotFound {
        err!(NOT_PACKED, path = sound)
    } else {
        err!(SOUND_IO, path = sound, reason = error)
    }
}

/// The sound file `sound` of a pack without its product.
fn read_as_it_is(source: &dyn ContentSource, sound: &str) -> Result<SoundFile> {
    let failed = |e: std::io::Error| read_failed(source, sound, &e);
    let (time, kept) = if source.size(sound).map_err(failed)? <= AUTO_DECODED_BYTES {
        let clip = decode(sound, &source.read(sound).map_err(failed)?)?;
        let time = ClipTime {
            frames: clip.frames(),
            rate: clip.rate(),
        };
        (time, Kept::Clip(Arc::new(clip)))
    } else {
        let mut reader = source.open(sound).map_err(failed)?;
        (time_of(&read_info(sound, &mut reader)?), Kept::File)
    };
    Ok(SoundFile {
        time,
        loop_points: None,
        kept,
    })
}

fn time_of(info: &WavInfo) -> ClipTime {
    ClipTime {
        frames: info.frames,
        rate: info.rate,
    }
}

/// The cooked sound `product` as its load type says to keep it.
fn hold(sound: &str, product: SoundProduct) -> Result<SoundFile> {
    let time = ClipTime {
        frames: product.frames,
        rate: product.rate,
    };
    let loop_points = product.loop_points;
    let kept = match product.load {
        LoadType::Auto | LoadType::Decoded => {
            let mut clip = decode(sound, &product.data)?;
            if let Some(points) = loop_points {
                clip = clip.with_loop(points)?;
            }
            Kept::Clip(Arc::new(clip))
        }
        LoadType::Streamed
            if read_info(sound, &mut Cursor::new(&product.data)).is_ok_and(|i| streams(&i)) =>
        {
            Kept::Wav(product.data.into())
        }
        LoadType::Compressed | LoadType::Streamed => Kept::Coded(product.data.into()),
    };
    Ok(SoundFile {
        time,
        loop_points,
        kept,
    })
}

/// The sound asset of the text `bytes` of the document `name`.
fn asset_of(name: &str, bytes: &[u8]) -> Result<SoundAsset> {
    let text =
        std::str::from_utf8(bytes).map_err(|_| bad_asset(name, "the text", "it is not UTF-8"))?;
    sound_asset_of(name, text)
}

#[cfg(feature = "live-reload")]
/// What the changed sound file `sound` is now; `given` is what changed (the file or its settings
/// document).
pub(crate) fn reload_file(
    source: &dyn ContentSource,
    sound: &str,
    given: Given<'_>,
) -> Result<SoundReload> {
    let file = read_file(source, sound, Some(given))?;
    Ok(SoundReload {
        files: vec![(sound.to_owned(), file)],
        asset: None,
    })
}

#[cfg(feature = "live-reload")]
/// What the sound asset `name` with the new text `bytes` is, with the files it names that are not
/// in `known`.
pub(crate) fn reload_asset(
    source: &dyn ContentSource,
    name: &str,
    bytes: &[u8],
    known: &BTreeSet<String>,
) -> Result<SoundReload> {
    let asset = asset_of(name, bytes)?;
    let mut files: Vec<(String, SoundFile)> = Vec::new();
    for clip in &asset.clips {
        let path = &clip.sound;
        if !known.contains(path) && !files.iter().any(|(f, _)| f == path) {
            files.push((path.clone(), read_file(source, path, None)?));
        }
    }
    Ok(SoundReload {
        files,
        asset: Some((name.to_owned(), asset)),
    })
}

impl SoundFiles {
    /// The sounds of the project in `source`, none read yet.
    pub(crate) fn new(source: Arc<dyn ContentSource>) -> Self {
        Self {
            source,
            files: BTreeMap::new(),
            sounds: BTreeMap::new(),
        }
    }

    /// The length of each clip of `asset`, whose files are all read.
    fn loaded(&self, asset: SoundAsset) -> Result<Arc<LoadedSound>> {
        let time = |sound: &str| {
            let file = self.files.get(sound);
            file.map(|f| f.time)
                .ok_or_else(|| AtlasError::Internal(format!("the sound {sound} is not read")))
        };
        let times = asset.clips.iter().map(|clip| time(&clip.sound));
        let times = times.collect::<Result<Vec<_>>>()?;
        Ok(Arc::new(LoadedSound { asset, times }))
    }

    /// The sound `name` with every file it plays read, once.
    ///
    /// # Errors
    /// `ATL-AUDIO-0006` and `0007` for a path outside the project or a file that cannot be read
    /// (`ATL-PACK-0014` for a file a pack does not hold),
    /// the errors of the decoders, `ATL-IMPORT-0005` and `ATL-AUDIO-0014` for settings that are not
    /// valid or do not fit, `ATL-PACK-0013` for a damaged product, and those of `sound_asset_of` for
    /// a `.atl` name.
    pub(crate) fn load(&mut self, name: &str) -> Result<Arc<LoadedSound>> {
        if let Some(sound) = self.sounds.get(name) {
            return Ok(Arc::clone(sound));
        }
        check_sound_path(name)?;
        let asset = if name.ends_with(ASSET_SUFFIX) {
            let bytes = self
                .source
                .read(name)
                .map_err(|e| read_failed(self.source.as_ref(), name, &e))?;
            asset_of(name, &bytes)?
        } else {
            SoundAsset::plain(name)
        };
        for clip in &asset.clips {
            if !self.files.contains_key(&clip.sound) {
                let file = read_file(self.source.as_ref(), &clip.sound, None)?;
                self.files.insert(clip.sound.clone(), file);
            }
        }
        let sound = self.loaded(asset)?;
        self.sounds.insert(name.to_owned(), Arc::clone(&sound));
        Ok(sound)
    }

    /// Whether the sound `name` is read.
    pub(crate) fn has(&self, name: &str) -> bool {
        self.sounds.contains_key(name)
    }

    /// The paths of the files read.
    #[cfg(feature = "live-reload")]
    pub(crate) fn known(&self) -> BTreeSet<String> {
        self.files.keys().cloned().collect()
    }

    /// The sound file that `path` is, or is the settings document of.
    #[cfg(feature = "live-reload")]
    pub(crate) fn file_of<'a>(&self, path: &'a str) -> Option<&'a str> {
        let of = path.strip_suffix(ASSET_SUFFIX);
        [Some(path), of]
            .into_iter()
            .flatten()
            .find(|f| self.files.contains_key(*f))
    }

    /// Whether `path` is a sound asset that is in use.
    #[cfg(feature = "live-reload")]
    pub(crate) fn has_asset(&self, path: &str) -> bool {
        path.ends_with(ASSET_SUFFIX) && self.sounds.contains_key(path)
    }

    /// Takes `reload` in: from now on its files and its asset are what plays, with their length. A
    /// voice that plays keeps what it plays.
    #[cfg(feature = "live-reload")]
    pub(crate) fn swap(&mut self, reload: SoundReload) -> Result<()> {
        let only_new = reload.asset.is_some();
        for (path, file) in reload.files {
            // A file an asset names may have been read, or reloaded, since.
            if !(only_new && self.files.contains_key(&path)) {
                self.files.insert(path, file);
            }
        }
        if let Some((name, asset)) = reload.asset {
            let sound = self.loaded(asset)?;
            self.sounds.insert(name, sound);
        }
        let names: Vec<String> = self.sounds.keys().cloned().collect();
        for name in names {
            let Some(old) = self.sounds.get(&name) else {
                continue;
            };
            let sound = self.loaded(old.asset.clone())?;
            self.sounds.insert(name, sound);
        }
        Ok(())
    }

    /// How the file `sound` is kept.
    #[cfg(test)]
    pub(crate) fn file(&self, sound: &str) -> Option<&SoundFile> {
        self.files.get(sound)
    }

    /// The decoded samples of the file `sound`, when it is kept so.
    pub(crate) fn clip(&self, sound: &str) -> Option<&Arc<Clip>> {
        match self.files.get(sound)?.kept {
            Kept::Clip(ref clip) => Some(clip),
            _ => None,
        }
    }

    /// What a voice of the file `sound` plays.
    pub(crate) fn sound(&self, sound: &str) -> Result<Sound> {
        let file = self
            .files
            .get(sound)
            .ok_or_else(|| AtlasError::Internal(format!("the sound {sound} is not read")))?;
        let points = file.loop_points;
        match &file.kept {
            Kept::Clip(clip) => Ok(Sound::Clip(Arc::clone(clip))),
            Kept::Coded(bytes) => {
                let bytes = Arc::clone(bytes);
                CodedStream::open(sound, bytes, file.time.frames, points).map(Sound::Coded)
            }
            Kept::Wav(bytes) => {
                let stream = WavStream::open(sound, Cursor::new(Arc::clone(bytes)))?;
                stream.with_loop(points).map(Sound::Stream)
            }
            Kept::File => {
                let failed = |e: std::io::Error| err!(SOUND_IO, path = sound, reason = e);
                let reader = self.source.open(sound).map_err(failed)?;
                WavStream::open(sound, reader)?
                    .with_loop(points)
                    .map(Sound::Stream)
            }
        }
    }
}
