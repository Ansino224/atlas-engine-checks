//! How an update source is read (INS-8, sections 7.2 and 7.3 of the beta installer design): the
//! [`Fetch`] trait with a folder and an HTTPS implementation, and the GitHub token of the person's
//! own `gh`, which lives in memory for one check only.
//!
//! **The token.** [`authorization`] is the one place that turns a [`Token`] into a header, and it
//! refuses any address outside `https://api.github.com/`. A [`Token`] has no text form: `Debug`
//! hides it, and no error here holds an address, a header or an answer's text.

use std::ffi::OsString;
use std::io::{ErrorKind, Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::process::{Command, Stdio};

use atlas_core::{err, Result};
#[cfg(feature = "system")]
use atlas_platform_glue::http::{self, HttpError};

use crate::errors::NOT_SIGNED_IN;
use crate::manifest::RelPath;

/// The only addresses the token is sent to. The closing `/` ends the host name.
pub const GITHUB_API: &str = "https://api.github.com/"; // fixed: design section 7.2
/// The longest token taken from `gh`, in bytes.
const MAX_TOKEN: usize = 4096; // fixed: far above GitHub's token lengths, below a header's limit

/// No console window flashes when the Hub, a window program, asks `gh`.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000; // fixed: the Windows process creation flag

/// A GitHub token. It cannot be printed: `Debug` gives `Token(hidden)` and there is no `Display`.
pub struct Token(String);

impl std::fmt::Debug for Token {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Token(hidden)")
    }
}

impl Token {
    /// The token in `text` (an end of line after it is dropped); `None` for text that is empty,
    /// too long or holds anything but printable ASCII, which could add a header of its own.
    #[must_use]
    pub fn new(text: &str) -> Option<Self> {
        let word = text.trim_end_matches(['\r', '\n']);
        let plain = !word.is_empty() && word.bytes().all(|b| b.is_ascii_graphic());
        (plain && word.len() <= MAX_TOKEN).then(|| Self(word.to_owned()))
    }
}

/// Who gives the GitHub token.
pub trait SignIn {
    /// The token, asked for when it is needed.
    ///
    /// # Errors
    /// `ATL-INSTALL-0019` when the person is not signed in.
    fn token(&mut self) -> Result<Token>;
}

/// The GitHub command line of the person (`gh auth token`).
#[derive(Clone, Debug)]
pub struct GhCli {
    program: OsString,
}

impl Default for GhCli {
    fn default() -> Self {
        Self::named("gh")
    }
}

impl GhCli {
    /// The program `program` in place of `gh`.
    #[must_use]
    pub fn named(program: &str) -> Self {
        Self {
            program: program.into(),
        }
    }
}

impl SignIn for GhCli {
    fn token(&mut self) -> Result<Token> {
        let mut command = Command::new(&self.program);
        command
            .args(["auth", "token", "--hostname", "github.com"])
            .env("GH_PROMPT_DISABLED", "1")
            .env("GH_NO_UPDATE_NOTIFIER", "1")
            .stdin(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut command, CREATE_NO_WINDOW);
        let refused = |reason: &str| err!(NOT_SIGNED_IN, reason = reason);
        match command.output() {
            Ok(answer) if answer.status.success() => std::str::from_utf8(&answer.stdout)
                .ok()
                .and_then(Token::new)
                .ok_or_else(|| refused("`gh` gave no token")),
            Ok(_) => Err(refused("`gh` is logged out")),
            Err(error) if error.kind() == ErrorKind::NotFound => {
                Err(refused("the GitHub command line `gh` is not installed"))
            }
            Err(_) => Err(refused("the GitHub command line `gh` did not start")),
        }
    }
}

/// One thing to read.
#[derive(Clone, Copy, Debug)]
pub struct FetchRequest<'a> {
    /// The address, or the file's name for a [`FolderFetch`].
    pub url: &'a str,
    /// The token, for [`GITHUB_API`] only.
    pub token: Option<&'a Token>,
    /// The media type asked for.
    pub accept: &'a str,
    /// The first and the last byte asked for, counted from 0; without it, everything. An answer
    /// may still be the whole file, with the status 200.
    pub range: Option<(u64, u64)>,
    /// The largest answer taken, in bytes.
    pub limit: usize,
}

/// What was read. Its text is hostile.
pub struct Fetched {
    /// The HTTP status; a file read is 200, a part of one 206 and a file that is not there 404.
    pub status: u32,
    /// Where a redirect points. It may hold a signature: never print it.
    pub location: Option<String>,
    /// What a 206 answer says it holds: the first byte, the last and the size of the whole file.
    pub range: Option<(u64, u64, u64)>,
    /// The bytes of a 200 or a 206 answer.
    pub body: Vec<u8>,
}

/// Why nothing was read: one line for the person, with no address in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FetchError(pub String);

/// Reads one thing, whole, without following a redirect.
pub trait Fetch {
    /// Reads `request`.
    ///
    /// # Errors
    /// Why there is no answer.
    fn get(&mut self, request: &FetchRequest<'_>) -> std::result::Result<Fetched, FetchError>;
}

/// The `Authorization` header of `request`: none without a token.
///
/// # Errors
/// A token on an address outside [`GITHUB_API`]: nothing is sent.
pub fn authorization(
    request: &FetchRequest<'_>,
) -> std::result::Result<Option<String>, FetchError> {
    match request.token {
        None => Ok(None),
        Some(token) if request.url.starts_with(GITHUB_API) => {
            Ok(Some(format!("Bearer {}", token.0)))
        }
        Some(_) => Err(FetchError(format!("the sign-in goes only to {GITHUB_API}"))),
    }
}

/// The files of one folder.
#[derive(Clone, Debug)]
pub struct FolderFetch {
    /// The folder.
    pub folder: PathBuf,
}

impl Fetch for FolderFetch {
    fn get(&mut self, request: &FetchRequest<'_>) -> std::result::Result<Fetched, FetchError> {
        let name = request.url;
        let failed = |why: String| FetchError(format!("{}: {why}", name.escape_debug()));
        if RelPath::new(name).map_or(true, |path| path.depth() != 1) {
            return Err(failed("it is not a plain file name".to_owned()));
        }
        let mut file = match std::fs::File::open(self.folder.join(name)) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::NotFound => {
                return Ok(Fetched {
                    status: 404,
                    location: None,
                    range: None,
                    body: Vec::new(),
                })
            }
            Err(error) => return Err(failed(error.to_string())),
        };
        let failed = |error: std::io::Error| failed(error.to_string());
        let mut body = Vec::new();
        if let Some((first, last)) = request.range {
            let total = file.metadata().map_err(failed)?.len();
            file.seek(SeekFrom::Start(first)).map_err(failed)?;
            let length = last.saturating_sub(first).saturating_add(1);
            file.take(length.min(request.limit as u64))
                .read_to_end(&mut body)
                .map_err(failed)?;
            return Ok(Fetched {
                status: 206,
                location: None,
                range: Some((first, last, total)),
                body,
            });
        }
        // One byte over the limit is enough to know it is over.
        let most = (request.limit as u64).saturating_add(1);
        file.take(most).read_to_end(&mut body).map_err(failed)?;
        if body.len() > request.limit {
            return Err(FetchError(format!(
                "{}: it is larger than {} bytes",
                name.escape_debug(),
                request.limit
            )));
        }
        Ok(Fetched {
            status: 200,
            location: None,
            range: None,
            body,
        })
    }
}

/// The longest one exchange may take.
#[cfg(feature = "system")]
const TIME: std::time::Duration = std::time::Duration::from_secs(30); // fixed: a person waits for the check

/// HTTPS, through the operating system's client and the person's proxy. It sends the media type,
/// the name `atlas-engine` and, to [`GITHUB_API`] only, the token; nothing about the person, the
/// machine or the releases installed.
#[cfg(feature = "system")]
#[derive(Clone, Copy, Debug, Default)]
pub struct WebFetch;

#[cfg(feature = "system")]
impl Fetch for WebFetch {
    fn get(&mut self, request: &FetchRequest<'_>) -> std::result::Result<Fetched, FetchError> {
        let sign_in = authorization(request)?;
        let mut headers = vec![("Accept", request.accept)];
        if let Some(value) = &sign_in {
            headers.push(("X-GitHub-Api-Version", "2022-11-28"));
            headers.push(("Authorization", value));
        }
        let answer = http::get(&http::Request {
            url: request.url,
            headers: &headers,
            range: request.range,
            limit: request.limit,
            time: TIME,
        });
        answer
            .map(|answer| Fetched {
                status: answer.status,
                location: answer.location,
                range: answer.range.map(|r| (r.first, r.last, r.total)),
                body: answer.body,
            })
            .map_err(|error| FetchError(reason(error)))
    }
}

/// Why an exchange failed, in words, without the address.
#[cfg(feature = "system")]
fn reason(error: HttpError) -> String {
    match error {
        HttpError::NotHttps => "only https addresses are read".to_owned(),
        HttpError::BadUrl | HttpError::BadHeader => "the address is not a plain one".to_owned(),
        HttpError::TooLarge => "the answer is larger than its limit".to_owned(),
        HttpError::TimedOut => "there was no answer in time".to_owned(),
        HttpError::Os(12_007) => "the host was not found; is the network on?".to_owned(),
        HttpError::Os(12_029 | 12_030) => "the connection was refused or lost".to_owned(),
        HttpError::Os(12_175) => "the host's certificate was not accepted".to_owned(),
        HttpError::Os(code) => format!("the system's error {code}"),
        HttpError::Unsupported => "this system has no HTTPS client here".to_owned(),
    }
}
