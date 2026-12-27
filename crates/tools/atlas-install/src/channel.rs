//! `channel.atl` (section 4 of the beta installer design): per channel, the newest release, its
//! payload's file name, size and SHA-256, and the SHA-256 of the payload's `release.atl`. The
//! release step (`atlas-ci beta`, INS-6) writes it beside the payload and a copy at the top of
//! the folder source; the update check (INS-8) reads it.

use atlas_core::Result;
use atlas_reflect::Value;

use crate::doc::{bad, object, read, text, write, Fields};
use crate::manifest::{hex, unhex, version_ok};

/// The channel file's name, beside a payload and in a folder source.
pub const CHANNEL_FILE: &str = "channel.atl"; // fixed: section 4 of the beta installer design
/// The channel file's format version (`docs/reference/formats.toml`, `channel`).
pub const CHANNEL_VERSION: u32 = 1; // fixed: format version, raised with a fixture and a migration
const DOC_TYPE: &str = "channel"; // fixed: the format's document type
const MAX_NAME: usize = 128; // fixed: a channel word or a payload file name, far below a hostile text

/// The newest release of one channel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChannelEntry {
    /// The channel (`beta`): lowercase letters, digits and `-`.
    pub channel: String,
    /// Its newest version.
    pub version: String,
    /// The payload zip's file name, beside this file: a plain name ending `.zip`.
    pub payload: String,
    /// The payload's size in bytes.
    pub size: u64,
    /// The payload's SHA-256.
    pub sha256: [u8; 32],
    /// The SHA-256 of the payload's `release.atl`.
    pub release_sha256: [u8; 32],
}

/// A channel file: one entry per channel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Channel {
    /// One entry per channel, each channel once.
    pub channels: Vec<ChannelEntry>,
}

/// A plain file name ending `.zip`: no folder, drive or parent part, letters, digits, `.`, `-`
/// and `_` only.
fn payload_ok(name: &str) -> bool {
    name.len() <= MAX_NAME
        && name
            .strip_suffix(".zip")
            .is_some_and(|stem| !stem.is_empty() && !stem.starts_with('.'))
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

/// Whether `name` is a channel name.
pub(crate) fn channel_ok(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_NAME
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

impl Channel {
    /// Checks the file.
    ///
    /// # Errors
    /// `ATL-INSTALL-0001` for a bad channel name, version or payload name, or a channel named
    /// twice.
    pub fn check(&self) -> Result<()> {
        self.check_as(CHANNEL_FILE)
    }

    fn check_as(&self, file: &str) -> Result<()> {
        for (index, entry) in self.channels.iter().enumerate() {
            if !channel_ok(&entry.channel) {
                let reason = format!("`{}` is not a channel name", entry.channel.escape_debug());
                return Err(bad(file, reason));
            }
            if self.channels[..index]
                .iter()
                .any(|e| e.channel == entry.channel)
            {
                return Err(bad(file, format!("`{}` is named twice", entry.channel)));
            }
            if !version_ok(&entry.version) {
                let reason = format!(
                    "`{}` is not a release version",
                    entry.version.escape_debug()
                );
                return Err(bad(file, reason));
            }
            if !payload_ok(&entry.payload) {
                let reason = format!(
                    "`{}` is not a plain zip file name",
                    entry.payload.escape_debug()
                );
                return Err(bad(file, reason));
            }
        }
        Ok(())
    }

    /// Reads a channel file.
    ///
    /// # Errors
    /// A format error, or `ATL-INSTALL-0001` for a file that does not pass [`Channel::check`].
    pub fn parse(file: &str, text: &str) -> Result<Self> {
        let mut fields = read(file, text, DOC_TYPE, CHANNEL_VERSION, &["channels"])?;
        let keys = [
            "channel",
            "version",
            "payload",
            "size",
            "sha256",
            "release_sha256",
        ];
        let mut channels = Vec::new();
        for value in fields.list("channels")? {
            let mut entry = Fields::of(file, value, &keys)?;
            channels.push(ChannelEntry {
                channel: entry.text("channel")?,
                version: entry.text("version")?,
                payload: entry.text("payload")?,
                size: entry.number("size")?,
                sha256: unhex(file, &entry.text("sha256")?)?,
                release_sha256: unhex(file, &entry.text("release_sha256")?)?,
            });
        }
        let channel = Self { channels };
        channel.check_as(file)?;
        Ok(channel)
    }

    /// The canonical text.
    ///
    /// # Errors
    /// `ATL-INSTALL-0001` when the file does not pass [`Channel::check`].
    pub fn to_text(&self) -> Result<String> {
        self.check()?;
        let channels = self.channels.iter().map(|entry| {
            object(vec![
                ("channel", text(&entry.channel)),
                ("version", text(&entry.version)),
                ("payload", text(&entry.payload)),
                ("size", Value::UInt(entry.size)),
                ("sha256", text(&hex(&entry.sha256))),
                ("release_sha256", text(&hex(&entry.release_sha256))),
            ])
        });
        write(
            DOC_TYPE,
            CHANNEL_VERSION,
            object(vec![("channels", Value::List(channels.collect()))]),
        )
    }

    /// The entry of `channel`, if the file names it.
    #[must_use]
    pub fn newest(&self, channel: &str) -> Option<&ChannelEntry> {
        self.channels.iter().find(|entry| entry.channel == channel)
    }
}
