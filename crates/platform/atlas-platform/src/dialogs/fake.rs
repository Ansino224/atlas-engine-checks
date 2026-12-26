//! The headless dialogs: a test is the person who answers them.

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};

use atlas_core::Result;

use super::{DialogBackend, DialogRequest, Pick, ShowCommand};

#[derive(Debug, Default)]
struct Seen {
    requests: Vec<DialogRequest>,
    launched: Vec<ShowCommand>,
}

/// Dialogs nobody sees. A clone is the same one: a test keeps one clone to answer, and gives the
/// other to [`super::Dialogs::new`].
#[derive(Clone, Debug)]
pub struct FakeDialogs {
    seen: Arc<Mutex<Seen>>,
    person: Sender<Option<Vec<PathBuf>>>,
    answers: Arc<Mutex<Receiver<Option<Vec<PathBuf>>>>>,
}

impl Default for FakeDialogs {
    fn default() -> Self {
        Self::new()
    }
}

impl FakeDialogs {
    /// Dialogs with no answer yet: the next dialog stays open until [`FakeDialogs::answer`].
    #[must_use]
    pub fn new() -> Self {
        let (person, answers) = channel();
        Self {
            seen: Arc::default(),
            person,
            answers: Arc::new(Mutex::new(answers)),
        }
    }

    /// Answers the open dialog, or the next one: the paths, or none to cancel.
    pub fn answer(&self, picked: Option<Vec<PathBuf>>) {
        // The receiver lives as long as this value.
        let _ = self.person.send(picked);
    }

    /// The dialogs shown, in order.
    #[must_use]
    pub fn requests(&self) -> Vec<DialogRequest> {
        self.seen().requests.clone()
    }

    /// The file managers started, in order.
    #[must_use]
    pub fn launched(&self) -> Vec<ShowCommand> {
        self.seen().launched.clone()
    }

    fn seen(&self) -> std::sync::MutexGuard<'_, Seen> {
        self.seen.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl DialogBackend for FakeDialogs {
    fn dialog(&mut self, request: &DialogRequest) -> Result<Pick> {
        self.seen().requests.push(request.clone());
        // Only the receiver goes with the dialog: with every clone gone, it is a cancel.
        let answers = Arc::clone(&self.answers);
        Ok(Box::new(move || {
            let answers = answers.lock().unwrap_or_else(PoisonError::into_inner);
            answers.recv().ok().flatten()
        }))
    }

    fn launch(&mut self, command: &ShowCommand) -> Result<()> {
        self.seen().launched.push(command.clone());
        Ok(())
    }
}
