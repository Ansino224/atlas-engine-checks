//! The update sources (`config/sources.atl`) and the update check (INS-8, sections 7.1, 7.2 and
//! 7.4 of the beta installer design): ask each source in order for the newest release of the
//! channel, take the first that answers, and compare it with the releases installed.
//!
//! Nothing here runs on its own: a check happens when a person asks for one, and it changes
//! nothing. What a source answers is hostile: bounded in size, read into checked values, and
//! never shown unless it passed the check of its kind.

use std::path::Path;

use atlas_core::{err, AtlasError, Result};
use atlas_reflect::Value;

use crate::channel::{channel_ok, Channel, ChannelEntry, CHANNEL_FILE};
use crate::doc::{bad, object, read, read_doc, text, write, Fields};
use crate::errors::{BAD_SOURCE, NOT_SIGNED_IN, NO_INSTALL, NO_SOURCE, SOURCE_FAILED};
use crate::fetch::{
    Fetch, FetchError, FetchRequest, Fetched, FolderFetch, SignIn, Token, GITHUB_API,
};
use crate::installed::{version_order, InstalledState, INSTALLED_FILE};
use crate::json::{self, Json};
use crate::sentinel::write_atomic;

/// The sources file, relative to the install folder.
pub const SOURCES_FILE: &str = "config/sources.atl"; // fixed: the layout of the beta installer, section 3
/// The sources file's format version (`docs/reference/formats.toml`, `sources`).
pub const SOURCES_VERSION: u32 = 1; // fixed: format version, raised with a fixture and a migration
/// The channel of a new sources file.
pub const DEFAULT_CHANNEL: &str = "beta"; // fixed: the only channel of the beta
/// The most sources a file may name.
pub const MAX_SOURCES: usize = 16; // fixed: each is asked in turn; far above what a person adds
const DOC_TYPE: &str = "sources"; // fixed: the format's document type
const MAX_PLACE: usize = 1024; // fixed: a folder path, as `installed.atl` bounds a source
const MAX_CHANNEL: usize = 64 * 1024; // fixed: a channel file is under 1 KiB
const MAX_LIST: usize = 8 * 1024 * 1024; // fixed: 30 releases with long notes are under 1 MiB
const MAX_PAYLOAD: u64 = u32::MAX as u64; // fixed: the payload zip has no zip64 (L-install-05)
const MAX_REDIRECTS: usize = 3; // fixed: GitHub answers an asset with one
const JSON: &str = "application/vnd.github+json"; // fixed: GitHub's media type
pub(crate) const BYTES: &str = "application/octet-stream"; // fixed: asks for the asset itself

/// One place that offers releases.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// A folder with `channel.atl`: its full path.
    Folder(String),
    /// The releases of a GitHub repository: `owner/repo`.
    Github(String),
}

impl Source {
    /// The source of `kind` (`folder` or `github`) at `place`, checked.
    ///
    /// # Errors
    /// `ATL-INSTALL-0018` for another kind, a folder that is not a full path, or a repository
    /// that is not `owner/repo`.
    pub fn new(kind: &str, place: &str) -> Result<Self> {
        let refused = |reason: String| Err(err!(BAD_SOURCE, reason = reason));
        let shown = place.escape_debug();
        if place.len() > MAX_PLACE {
            return refused("its place is too long".to_owned());
        }
        match kind {
            "folder" if Path::new(place).is_absolute() && !place.contains(char::is_control) => {
                Ok(Self::Folder(place.to_owned()))
            }
            "folder" => refused(format!("`{shown}` is not the full path of a folder")),
            "github" if repository_ok(place) => Ok(Self::Github(place.to_owned())),
            "github" => refused(format!("`{shown}` is not `owner/repo`")),
            _ => refused(format!("`{}` is not a kind of source", kind.escape_debug())),
        }
    }

    /// Its kind and its place, as [`Source::new`] takes them.
    fn parts(&self) -> (&'static str, &str) {
        match self {
            Self::Folder(place) => ("folder", place),
            Self::Github(place) => ("github", place),
        }
    }
}

impl std::fmt::Display for Source {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (kind, place) = self.parts();
        write!(f, "{kind} {place}")
    }
}

/// Whether `place` is `owner/repo` in the letters GitHub gives names, so it is one plain piece of
/// an address: no other separator, no dot folder, no query.
fn repository_ok(place: &str) -> bool {
    let plain = |name: &str, most: usize, more: &str| {
        !name.is_empty()
            && name.len() <= most
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || more.contains(c))
    };
    place.split_once('/').is_some_and(|(owner, repo)| {
        plain(owner, 39, "-") && plain(repo, 100, "-_.") && repo != "." && repo != ".."
    })
}

/// Whether `version` is a semantic version (2.0.0): anything else has no place in the order.
fn semver_ok(version: &str) -> bool {
    let number = |part: &str| {
        !part.is_empty()
            && part.bytes().all(|b| b.is_ascii_digit())
            && (part == "0" || !part.starts_with('0'))
    };
    let word = |part: &str| {
        !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    };
    let (rest, build) = match version.split_once('+') {
        Some((rest, build)) => (rest, Some(build)),
        None => (version, None),
    };
    let (core, pre) = match rest.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (rest, None),
    };
    core.split('.').count() == 3
        && core.split('.').all(number)
        && build.is_none_or(|build| build.split('.').all(word))
        && pre.is_none_or(|pre| {
            pre.split('.').all(|part| {
                word(part) && (number(part) || !part.bytes().all(|b| b.is_ascii_digit()))
            })
        })
}

/// What is installed in `root`.
pub(crate) fn installed(root: &Path) -> Result<InstalledState> {
    read_doc(root, INSTALLED_FILE, InstalledState::parse)?
        .ok_or_else(|| err!(NO_INSTALL, folder = root.display()))
}

/// `sources.atl`: where updates come from, in the order they are asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sources {
    /// The channel followed.
    pub channel: String,
    /// The sources.
    pub sources: Vec<Source>,
}

impl Default for Sources {
    fn default() -> Self {
        Self {
            channel: DEFAULT_CHANNEL.to_owned(),
            sources: Vec::new(),
        }
    }
}

impl Sources {
    /// Reads a sources file.
    ///
    /// # Errors
    /// A format error, `ATL-INSTALL-0001` for a bad file, `0018` for a bad source in it.
    pub fn parse(file: &str, text: &str) -> Result<Self> {
        let mut fields = read(
            file,
            text,
            DOC_TYPE,
            SOURCES_VERSION,
            &["channel", "sources"],
        )?;
        let mut sources = Self {
            channel: fields.text("channel")?,
            sources: Vec::new(),
        };
        if !channel_ok(&sources.channel) {
            return Err(bad(file, "`channel` is not a channel name"));
        }
        for value in fields.list("sources")? {
            let mut source = Fields::of(file, value, &["kind", "place"])?;
            sources.add(Source::new(&source.text("kind")?, &source.text("place")?)?)?;
        }
        Ok(sources)
    }

    /// The canonical text.
    ///
    /// # Errors
    /// `ATL-INSTALL-0001` for a bad channel name.
    pub fn to_text(&self) -> Result<String> {
        if !channel_ok(&self.channel) {
            return Err(bad(SOURCES_FILE, "`channel` is not a channel name"));
        }
        let sources = self.sources.iter().map(|source| {
            let (kind, place) = source.parts();
            object(vec![("kind", text(kind)), ("place", text(place))])
        });
        write(
            DOC_TYPE,
            SOURCES_VERSION,
            object(vec![
                ("channel", text(&self.channel)),
                ("sources", Value::List(sources.collect())),
            ]),
        )
    }

    /// The sources of the install in `root`; none when it has no sources file.
    ///
    /// # Errors
    /// `ATL-INSTALL-0017` when nothing is installed there, or as [`Sources::parse`].
    pub fn read(root: &Path) -> Result<Self> {
        installed(root)?;
        Ok(read_doc(root, SOURCES_FILE, Self::parse)?.unwrap_or_default())
    }

    /// Writes the sources of the install in `root`, whole or not at all.
    ///
    /// # Errors
    /// `ATL-INSTALL-0017` when nothing is installed there, or `0007`.
    pub fn write(&self, root: &Path) -> Result<()> {
        installed(root)?;
        write_atomic(&root.join(SOURCES_FILE), &self.to_text()?)
    }

    /// Adds `source` at the end.
    ///
    /// # Errors
    /// `ATL-INSTALL-0018` when it is there already or the list is full.
    pub fn add(&mut self, source: Source) -> Result<()> {
        let refused = |reason: String| Err(err!(BAD_SOURCE, reason = reason));
        if self.sources.contains(&source) {
            return refused(format!("{source} is set already"));
        }
        if self.sources.len() >= MAX_SOURCES {
            return refused(format!("there are {MAX_SOURCES} sources already"));
        }
        self.sources.push(source);
        Ok(())
    }

    /// Removes the source number `number`, counted from 1, and gives it back.
    ///
    /// # Errors
    /// `ATL-INSTALL-0018` when there is none of that number.
    pub fn remove(&mut self, number: usize) -> Result<Source> {
        match number.checked_sub(1).filter(|&i| i < self.sources.len()) {
            Some(index) => Ok(self.sources.remove(index)),
            None => Err(err!(
                BAD_SOURCE,
                reason = format!("there is no source number {number}")
            )),
        }
    }
}

/// The newest release of the first source that answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Available {
    /// The source.
    pub source: Source,
    /// The release.
    pub entry: ChannelEntry,
    /// On GitHub, the number of the payload's file in the release, when the release has it.
    pub asset: Option<u64>,
}

/// What an update check found.
#[derive(Debug)]
pub struct UpdateCheck {
    /// The newest release installed; empty when the install holds none.
    pub installed: String,
    /// The newest release offered; `None` when no source answered.
    pub offered: Option<Available>,
    /// The sources asked before one answered, each with why it did not.
    pub failed: Vec<AtlasError>,
}

impl UpdateCheck {
    /// The release offered, when it is newer than every release installed: an older or equal one
    /// is never an update.
    #[must_use]
    pub fn update(&self) -> Option<&Available> {
        self.offered.as_ref().filter(|offered| {
            self.installed.is_empty()
                || version_order(&offered.entry.version, &self.installed).is_gt()
        })
    }
}

/// Asks the sources of the install in `root` for the newest release of its channel. `web` reads
/// GitHub, and `sign_in` gives the token when a GitHub source is asked, once for each.
///
/// # Errors
/// `ATL-INSTALL-0017` when nothing is installed in `root`, `0020` when it names no source, or the
/// error of reading the install's own files. A source that does not answer is in
/// [`UpdateCheck::failed`].
pub fn check_for_updates(
    root: &Path,
    web: &mut dyn Fetch,
    sign_in: &mut dyn SignIn,
) -> Result<UpdateCheck> {
    let newest = installed(root)?
        .releases
        .into_iter()
        .map(|release| release.version)
        .max_by(|a, b| version_order(a, b));
    let sources = Sources::read(root)?;
    if sources.sources.is_empty() {
        return Err(err!(NO_SOURCE));
    }
    let mut check = UpdateCheck {
        installed: newest.unwrap_or_default(),
        offered: None,
        failed: Vec::new(),
    };
    for source in sources.sources {
        let found = match &source {
            Source::Folder(folder) => {
                newest_in_folder(folder, &sources.channel).map(|entry| (entry, None))
            }
            Source::Github(repository) => sign_in
                .token()
                .map_err(|error| error.to_string())
                .and_then(|token| newest_on_github(repository, &sources.channel, web, &token)),
        };
        match found {
            Ok((entry, asset)) => {
                check.offered = Some(Available {
                    source,
                    entry,
                    asset,
                });
                break;
            }
            Err(reason) => check
                .failed
                .push(err!(SOURCE_FAILED, source = source, reason = reason)),
        }
    }
    Ok(check)
}

/// The newest release of `channel` in the channel file of a folder, or why there is none.
fn newest_in_folder(folder: &str, channel: &str) -> std::result::Result<ChannelEntry, String> {
    let answer = FolderFetch {
        folder: folder.into(),
    }
    .get(&FetchRequest {
        url: CHANNEL_FILE,
        token: None,
        accept: BYTES,
        range: None,
        limit: MAX_CHANNEL,
    })
    .map_err(|error| error.0)?;
    if answer.status != 200 {
        return Err(format!("it holds no {CHANNEL_FILE}"));
    }
    entry_of(&answer.body, channel)
}

/// The entry of `channel` in the bytes of a channel file. The text of a file that does not read
/// is not repeated: an answer is hostile.
fn entry_of(bytes: &[u8], channel: &str) -> std::result::Result<ChannelEntry, String> {
    let file = std::str::from_utf8(bytes)
        .ok()
        .and_then(|text| Channel::parse(CHANNEL_FILE, text).ok())
        .ok_or_else(|| format!("its {CHANNEL_FILE} is not one Atlas reads"))?;
    let entry = file
        .newest(channel)
        .ok_or_else(|| format!("it has no release of the channel {channel}"))?;
    if !semver_ok(&entry.version) {
        return Err("its version is not MAJOR.MINOR.PATCH with a prerelease".to_owned());
    }
    if entry.size == 0 || entry.size > MAX_PAYLOAD {
        return Err("the size it gives its payload is not possible".to_owned());
    }
    Ok(entry.clone())
}

/// The addresses of the releases of `repository`, a name [`Source::new`] checked.
fn releases_url(repository: &str) -> String {
    format!("{GITHUB_API}repos/{repository}/releases")
}

/// The address of the file number `asset` of a release of `repository`.
pub(crate) fn asset_url(repository: &str, asset: u64) -> String {
    format!("{}/assets/{asset}", releases_url(repository))
}

/// Reads the release file at `url` (an [`asset_url`]), or its part `range`. GitHub sends it on to
/// another host: every address it sends must be https and is asked without the token.
pub(crate) fn fetch_asset(
    web: &mut dyn Fetch,
    url: &str,
    token: &Token,
    range: Option<(u64, u64)>,
    limit: usize,
) -> std::result::Result<Fetched, FetchError> {
    let mut ask = |url: &str, token: Option<&Token>| {
        web.get(&FetchRequest {
            url,
            token,
            accept: BYTES,
            range,
            limit,
        })
    };
    let refused = |why: &str| Err(FetchError(why.to_owned()));
    let mut answer = ask(url, Some(token))?;
    for _ in 0..MAX_REDIRECTS {
        if !is_redirect(&answer) {
            return Ok(answer);
        }
        let Some(next) = answer.location.filter(|url| url.starts_with("https://")) else {
            return refused("it sends the download to an address that is not https");
        };
        answer = ask(&next, None)?;
    }
    if is_redirect(&answer) {
        return refused("it sends the download from one address to another without end");
    }
    Ok(answer)
}

/// The newest release of `channel` in the releases of a GitHub repository, and the number of its
/// payload's file. Every address with the token is made here, from the repository's checked name
/// and a number; an address GitHub sends is only ever asked without the token.
fn newest_on_github(
    repository: &str,
    channel: &str,
    web: &mut dyn Fetch,
    token: &Token,
) -> std::result::Result<(ChannelEntry, Option<u64>), String> {
    let list = web
        .get(&FetchRequest {
            url: &format!("{}?per_page=30", releases_url(repository)),
            token: Some(token),
            accept: JSON,
            range: None,
            limit: MAX_LIST,
        })
        .map_err(|error| error.0)?;
    if is_redirect(&list) {
        return Err("the repository has moved; add it by its present name".to_owned());
    }
    let (version, files) = newest_release(&body_of(list)?)
        .ok_or_else(|| format!("no release of it has a {CHANNEL_FILE}"))?;
    let number = |name: &str| files.iter().find(|(n, _)| n == name).map(|(_, id)| *id);
    let asset = number(CHANNEL_FILE).ok_or_else(|| format!("it holds no {CHANNEL_FILE}"))?;
    let url = asset_url(repository, asset);
    let answer = fetch_asset(web, &url, token, None, MAX_CHANNEL).map_err(|error| error.0)?;
    let entry = entry_of(&body_of(answer)?, channel)?;
    if entry.version != version {
        return Err(format!(
            "the {CHANNEL_FILE} of its release {version} names another version"
        ));
    }
    let payload = number(&entry.payload);
    Ok((entry, payload))
}

fn is_redirect(answer: &Fetched) -> bool {
    matches!(answer.status, 301 | 302 | 303 | 307 | 308)
}

/// The body of a good answer, or what its status says.
pub(crate) fn body_of(answer: Fetched) -> std::result::Result<Vec<u8>, String> {
    Err(match answer.status {
        200 | 206 => return Ok(answer.body),
        401 => err!(NOT_SIGNED_IN, reason = "GitHub did not accept the sign-in").to_string(),
        403 | 429 => "GitHub refuses for now: too many requests, or no access".to_owned(),
        404 => "it was not found with your GitHub account".to_owned(),
        status => format!("it answered with the status {status}"),
    })
}

/// A release of a list: its version and its files, each with its number.
type Listed = (String, Vec<(String, u64)>);

/// The newest published release of a list that has a channel file. Anything that does not fit is
/// passed over, so one odd release hides no other.
fn newest_release(list: &[u8]) -> Option<Listed> {
    let Json::List(releases) = json::parse(std::str::from_utf8(list).ok()?)? else {
        return None;
    };
    let candidate = |release: &Json| {
        let (Json::Text(tag), Json::Bool(false), Json::List(assets)) = (
            release.get("tag_name")?,
            release.get("draft")?,
            release.get("assets")?,
        ) else {
            return None;
        };
        let version = tag.strip_prefix('v').filter(|version| semver_ok(version))?;
        let file = |asset: &Json| match (asset.get("name")?, asset.get("id")?) {
            (Json::Text(name), Json::Whole(id)) => Some((name.clone(), *id)),
            _ => None,
        };
        let files: Vec<(String, u64)> = assets.iter().filter_map(file).collect();
        let offers = files.iter().any(|(name, _)| name == CHANNEL_FILE);
        offers.then(|| (version.to_owned(), files))
    };
    releases
        .iter()
        .filter_map(candidate)
        .max_by(|(a, _), (b, _)| version_order(a, b))
}
