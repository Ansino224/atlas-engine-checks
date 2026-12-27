//! What the presenters of a run take of its meshes between two pictures: what a live reload or an
//! entity made in the run added and freed, and the whole of another scene (APP-1).

use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use atlas_scene_render::{Shading, Uploads};

/// What changed in the meshes of a run since a presenter took it last ([`Changes::take`]).
#[derive(Clone, Debug, Default)]
pub(crate) struct Changes(Arc<Mutex<Waiting>>);

/// The changes a presenter did not take yet.
#[derive(Debug, Default)]
struct Waiting {
    /// The scene they lead to, as [`Snapshot::scene`](crate::Snapshot) counts them.
    turn: u32,
    uploads: Uploads,
    light: Option<NewLight>,
}

/// The shading of a scene that took the place of another (`None`: the engine defaults).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct NewLight(pub(crate) Option<Shading>);

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    // Plain values: a panic elsewhere cannot leave them half-written.
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Changes {
    /// The changes since the last call.
    #[cfg(test)]
    pub(crate) fn take(&self) -> Uploads {
        std::mem::take(&mut lock(&self.0).uploads)
    }

    /// The changes since the last call, for a picture of the scene `turn`, and its shading when it
    /// is another scene than that of the call before. `None` for a picture of the scene before the
    /// changes, which is still drawn with the objects it was made for.
    #[cfg_attr(
        not(any(test, feature = "window", feature = "capture")),
        expect(dead_code, reason = "the presenters take them")
    )]
    pub(crate) fn take_for(&self, turn: u32) -> Option<(Uploads, Option<NewLight>)> {
        let mut waiting = lock(&self.0);
        (waiting.turn <= turn).then(|| (std::mem::take(&mut waiting.uploads), waiting.light.take()))
    }
}

/// The [`Changes`] of every presenter alive that follows a run.
#[derive(Clone, Debug, Default)]
pub(crate) struct Followers(Arc<Mutex<Vec<Weak<Mutex<Waiting>>>>>);

impl Followers {
    /// A new one, which has everything of the scene `turn` as it is now.
    pub(crate) fn follow(&self, turn: u32) -> Changes {
        let changes = Changes::default();
        lock(&changes.0).turn = turn;
        lock(&self.0).push(Arc::downgrade(&changes.0));
        changes
    }

    /// Whether a presenter may follow (one that is gone is forgotten at the next send).
    pub(crate) fn any(&self) -> bool {
        !lock(&self.0).is_empty()
    }

    /// Hands `changes` to every presenter alive and forgets the others.
    pub(crate) fn send(&self, changes: &Uploads) {
        self.each(|waiting| waiting.uploads.add(changes.clone()));
    }

    /// Another scene, the `turn`-th, lit by `shading`: `changes` free what the one before had and
    /// add what this one has.
    pub(crate) fn turn(&self, turn: u32, changes: &Uploads, shading: Option<&Shading>) {
        self.each(|waiting| {
            waiting.turn = turn;
            waiting.uploads.add(changes.clone());
            waiting.light = Some(NewLight(shading.copied()));
        });
    }

    fn each(&self, mut give: impl FnMut(&mut Waiting)) {
        lock(&self.0).retain(|follower| {
            let follower = follower.upgrade();
            follower.is_some_and(|waiting| {
                give(&mut lock(&waiting));
                true
            })
        });
    }
}
