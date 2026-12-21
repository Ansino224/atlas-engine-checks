//! How far an install or an uninstall is, for a window that shows a bar (INS-7).

/// How far a run is: bytes of an install, steps of an uninstall. `done` never goes back and is
/// `total` when the run ends well.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    /// What is done.
    pub done: u64,
    /// All there is to do.
    pub total: u64,
}

/// Counts what is done and reports it.
pub(crate) struct Meter<'a> {
    at: Progress,
    report: Option<&'a mut dyn FnMut(Progress)>,
}

impl<'a> Meter<'a> {
    /// Counts to `total` and calls `report` at each step.
    pub(crate) fn new(total: u64, report: &'a mut dyn FnMut(Progress)) -> Self {
        Self {
            at: Progress { done: 0, total },
            report: Some(report),
        }
    }

    /// Reports nothing.
    #[cfg(feature = "payload")]
    pub(crate) fn silent() -> Self {
        Self {
            at: Progress::default(),
            report: None,
        }
    }

    /// `amount` more is done.
    pub(crate) fn add(&mut self, amount: u64) {
        if let Some(report) = self.report.as_mut() {
            self.at.done = self.at.done.saturating_add(amount).min(self.at.total);
            report(self.at);
        }
    }

    /// Everything is done.
    #[cfg(feature = "payload")]
    pub(crate) fn finish(&mut self) {
        self.add(u64::MAX);
    }
}

/// Counts the bytes written through it.
#[cfg(feature = "payload")]
pub(crate) struct Counted<'a, 'r, W> {
    out: W,
    meter: &'a mut Meter<'r>,
}

#[cfg(feature = "payload")]
impl<'a, 'r, W: std::io::Write> Counted<'a, 'r, W> {
    pub(crate) fn new(out: W, meter: &'a mut Meter<'r>) -> Self {
        Self { out, meter }
    }
}

#[cfg(feature = "payload")]
impl<W: std::io::Write> std::io::Write for Counted<'_, '_, W> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let written = self.out.write(bytes)?;
        self.meter.add(written as u64);
        Ok(written)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.out.flush()
    }
}
