//! Who makes a call: a person or an agent, with an id.

use std::fmt;

use atlas_core::{err, Result};

use crate::errors::BAD_ACTOR;

/// The longest actor id.
const MAX_ID: usize = 64; // fixed: an id is shown in the audit log and the activity feed

/// The kind of actor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ActorKind {
    /// A person at the keyboard.
    Person,
    /// An agent (any MCP client).
    Agent,
}

/// Who makes a call. Every call, result, audit line and undo entry carries one (CO1).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Actor {
    kind: ActorKind,
    id: String,
}

impl Actor {
    /// Creates an actor.
    ///
    /// # Errors
    /// `ATL-CMD-0012` if the id is empty, longer than 64 or has anything but visible ASCII.
    pub fn new(kind: ActorKind, id: &str) -> Result<Self> {
        let reason = if id.is_empty() {
            "the id is empty"
        } else if id.len() > MAX_ID {
            "the id is longer than 64 characters"
        } else if !id.bytes().all(|b| b.is_ascii_graphic()) {
            "the id has a character that is not visible ASCII"
        } else {
            return Ok(Self {
                kind,
                id: id.to_owned(),
            });
        };
        Err(err!(BAD_ACTOR, reason = reason))
    }

    /// A person with this id.
    ///
    /// # Errors
    /// See [`Actor::new`].
    pub fn person(id: &str) -> Result<Self> {
        Self::new(ActorKind::Person, id)
    }

    /// An agent with this id.
    ///
    /// # Errors
    /// See [`Actor::new`].
    pub fn agent(id: &str) -> Result<Self> {
        Self::new(ActorKind::Agent, id)
    }

    /// The kind.
    #[must_use]
    pub fn kind(&self) -> ActorKind {
        self.kind
    }

    /// The id.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }
}

impl fmt::Display for Actor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = match self.kind {
            ActorKind::Person => "person",
            ActorKind::Agent => "agent",
        };
        write!(f, "{kind}:{}", self.id)
    }
}
