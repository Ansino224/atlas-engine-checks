//! The clipboard of the platform: plain text in and out behind [`Clipboard`]. The editor and its
//! text fields talk to the trait; [`MemoryClipboard`] holds the text in memory (headless runs and
//! tests), [`SystemClipboard`] is the operating system's (feature `clipboard`, through the
//! `arboard` crate, which this file alone names).

use atlas_core::Result;

/// Plain text on a clipboard.
pub trait Clipboard {
    /// The text on the clipboard, if it holds text.
    fn read(&mut self) -> Option<String>;

    /// Puts text on the clipboard.
    ///
    /// # Errors
    /// `ATL-PLATFORM-0004` when the system clipboard refuses it.
    fn write(&mut self, text: &str) -> Result<()>;
}

/// A clipboard in memory: what was written last.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MemoryClipboard(Option<String>);

impl Clipboard for MemoryClipboard {
    fn read(&mut self) -> Option<String> {
        self.0.clone()
    }

    fn write(&mut self, text: &str) -> Result<()> {
        self.0 = Some(text.to_owned());
        Ok(())
    }
}

/// The operating system's clipboard.
#[cfg(feature = "clipboard")]
pub struct SystemClipboard(arboard::Clipboard);

#[cfg(feature = "clipboard")]
impl std::fmt::Debug for SystemClipboard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SystemClipboard").finish_non_exhaustive()
    }
}

#[cfg(feature = "clipboard")]
impl SystemClipboard {
    /// Opens the clipboard of the desktop session.
    ///
    /// # Errors
    /// `ATL-PLATFORM-0004` when there is none (no desktop session).
    pub fn open() -> Result<Self> {
        arboard::Clipboard::new().map(Self).map_err(|e| failed(&e))
    }
}

#[cfg(feature = "clipboard")]
fn failed(error: &arboard::Error) -> atlas_core::AtlasError {
    atlas_core::err!(crate::errors::CLIPBOARD_FAILED, reason = error.to_string())
}

#[cfg(feature = "clipboard")]
impl Clipboard for SystemClipboard {
    fn read(&mut self) -> Option<String> {
        self.0.get_text().ok()
    }

    fn write(&mut self, text: &str) -> Result<()> {
        self.0.set_text(text.to_owned()).map_err(|e| failed(&e))
    }
}

#[cfg(test)]
mod tests {
    use super::{Clipboard, MemoryClipboard};

    #[test]
    fn memory_clipboard_gives_back_the_last_text() {
        let mut c = MemoryClipboard::default();
        assert_eq!(c.read(), None);
        c.write("one").unwrap();
        c.write("two").unwrap();
        assert_eq!(c.read().as_deref(), Some("two"));
    }
}
