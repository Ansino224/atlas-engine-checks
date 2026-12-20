//! Fetching the payload of a release (INS-9, section 7.4 of the beta installer design): in pieces,
//! each checked to be the part asked for, so a download that was lost goes on where it stopped;
//! then the whole file against the size and SHA-256 `channel.atl` gives it.

use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::Path;

use atlas_core::{err, AtlasError, Result};

use crate::channel::ChannelEntry;
use crate::errors::{FILE_CHANGED, SOURCE_FAILED};
use crate::fetch::{Fetch, FetchRequest, Fetched, FolderFetch, SignIn, Token};
use crate::flush::flush;
use crate::install_source::hash_file;
use crate::journal::remove_file;
use crate::sentinel::io_error;
use crate::source::{asset_url, body_of, fetch_asset, Available, Source, BYTES};

/// The bytes asked for at a time: at 30 seconds an exchange it needs about one megabit a second.
pub(crate) const PIECE: u64 = 4 * 1024 * 1024; // fixed: a person's slow line still passes, a fast one waits little between pieces

/// Where the pieces come from.
enum Place<'a> {
    /// A folder source: the payload beside the channel file, or in the folder of its version, as
    /// `atlas-ci beta` leaves it.
    Folders([FolderFetch; 2]),
    /// The address of a GitHub asset, and the sign-in for it.
    Asset(String, Token, &'a mut dyn Fetch),
}

impl Place<'_> {
    /// The bytes `first` to `last` of the payload `entry`, as the source answers.
    fn get(
        &mut self,
        entry: &ChannelEntry,
        range: (u64, u64),
    ) -> std::result::Result<Fetched, String> {
        // A server may answer with the whole file.
        let limit = usize::try_from(entry.size).map_err(|_| "its payload is too large")?;
        match self {
            Self::Asset(url, token, web) => {
                fetch_asset(*web, url, token, Some(range), limit).map_err(|error| error.0)
            }
            Self::Folders(folders) => {
                for folder in folders {
                    let answer = folder
                        .get(&FetchRequest {
                            url: &entry.payload,
                            token: None,
                            accept: BYTES,
                            range: Some(range),
                            limit,
                        })
                        .map_err(|error| error.0)?;
                    if answer.status != 404 {
                        return Ok(answer);
                    }
                }
                Err(format!("it holds no {}", entry.payload))
            }
        }
    }
}

/// Fetches the payload of `offer` into the file `to`, `piece` bytes at a time, going on after what
/// `to` holds already. It ends with a file of the size and SHA-256 the channel names, or with an
/// error: a lost download keeps its part, and a file with another hash is removed.
///
/// # Errors
/// `ATL-INSTALL-0021` when the source does not give the parts asked for, `0019` when the person is
/// not signed in, `0010` for a payload that is not the one the channel names, `0007`.
pub(crate) fn download(
    offer: &Available,
    to: &Path,
    piece: u64,
    web: &mut dyn Fetch,
    sign_in: &mut dyn SignIn,
) -> Result<()> {
    let entry = &offer.entry;
    let mut have = match fs::symlink_metadata(to) {
        Ok(meta) if meta.is_file() && meta.len() <= entry.size => meta.len(),
        _ => {
            remove_file(to)?;
            0
        }
    };
    if have == entry.size && check_flushed(to, entry.size, &entry.sha256).is_ok() {
        return Ok(());
    }
    // The part of an earlier run may be damaged: then once more, from zero.
    let mut again = have > 0;
    let failed = |reason: String| -> AtlasError {
        err!(SOURCE_FAILED, source = offer.source, reason = reason)
    };
    let mut place = match &offer.source {
        Source::Folder(folder) => {
            let folder = Path::new(folder);
            Place::Folders(
                [folder.to_path_buf(), folder.join(&entry.version)]
                    .map(|folder| FolderFetch { folder }),
            )
        }
        Source::Github(repository) => {
            let Some(asset) = offer.asset else {
                return Err(failed(format!("its release holds no {}", entry.payload)));
            };
            Place::Asset(asset_url(repository, asset), sign_in.token()?, web)
        }
    };
    loop {
        while have < entry.size {
            let last = have.saturating_add(piece.max(1)).min(entry.size) - 1;
            let answer = place.get(entry, (have, last)).map_err(&failed)?;
            let (body, whole) = part_of(answer, (have, last), entry.size).map_err(&failed)?;
            if whole {
                have = 0;
            }
            append(to, have, &body)?;
            have += body.len() as u64;
        }
        let Err(error) = check_flushed(to, entry.size, &entry.sha256) else {
            return Ok(());
        };
        remove_file(to)?;
        if !std::mem::take(&mut again) {
            return Err(error);
        }
        have = 0;
    }
}

/// The bytes of `answer` to a request for `range` of a file of `total` bytes, and whether they are
/// the whole file; or why the answer is neither.
fn part_of(
    answer: Fetched,
    range: (u64, u64),
    total: u64,
) -> std::result::Result<(Vec<u8>, bool), String> {
    let (whole, named) = (answer.status == 200, answer.range);
    let body = body_of(answer)?;
    let length = body.len() as u64;
    if whole {
        return if length == total {
            Ok((body, true))
        } else {
            Err("its payload has another size than its channel.atl says".to_owned())
        };
    }
    let (first, last) = range;
    if length == 0 || length > last - first + 1 || named != Some((first, first + length - 1, total))
    {
        return Err("it did not give the part of the payload asked for".to_owned());
    }
    Ok((body, false))
}

/// Writes `body` after the first `have` bytes of the file at `to`, which holds exactly those; with
/// none it begins the file again.
fn append(to: &Path, have: u64, body: &[u8]) -> Result<()> {
    let mut options = OpenOptions::new();
    if have == 0 {
        options.write(true).create(true).truncate(true);
    } else {
        options.append(true);
    }
    options
        .open(to)
        .and_then(|mut file| file.write_all(body))
        .map_err(|error| io_error("write", to, &error))
}

/// [`check_payload`] of a file this or an earlier run wrote, flushed first: the next step names it.
fn check_flushed(path: &Path, size: u64, sha256: &[u8; 32]) -> Result<()> {
    let file = OpenOptions::new().append(true).open(path);
    flush(
        &file.map_err(|error| io_error("write", path, &error))?,
        path,
    )?;
    check_payload(path, size, sha256)
}

/// Checks that the file at `path` has `size` bytes and the SHA-256 `sha256`.
///
/// # Errors
/// `ATL-INSTALL-0010` when it has not, `0007` when it cannot be read.
pub(crate) fn check_payload(path: &Path, size: u64, sha256: &[u8; 32]) -> Result<()> {
    if hash_file(path)? == (size, *sha256) {
        return Ok(());
    }
    let reason = "its size or its SHA-256 is not the one channel.atl names";
    Err(err!(
        FILE_CHANGED,
        name = "the payload",
        file = "the download",
        reason = reason
    ))
}
