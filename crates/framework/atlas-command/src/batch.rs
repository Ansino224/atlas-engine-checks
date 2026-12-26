//! `cmd.batch`: many commands as one undo step, all-or-nothing or best-effort.

use atlas_core::{err, AtlasError, Result};
use atlas_reflect::Value;

use crate::actor::Actor;
use crate::dispatch::{execute, AuditOutcome, Dispatcher};
use crate::errors::{BAD_ARGUMENTS, BATCH_FAILED, NOT_ATOMIC, ROLLBACK_FAILED};
use crate::spec::{Inverse, Tier};

/// How a batch treats a failing step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BatchMode {
    /// Every step is checked first; if one fails while running, the earlier ones are undone.
    Atomic,
    /// Every step runs; each failure is reported and the other steps stay.
    BestEffort,
}

/// One step of a batch.
#[derive(Clone, Debug)]
pub struct Step {
    /// Command id.
    pub command: String,
    /// Arguments.
    pub args: Value,
}

impl Step {
    /// A step.
    #[must_use]
    pub fn new(command: &str, args: Value) -> Self {
        Self {
            command: command.to_owned(),
            args,
        }
    }
}

/// The answer to a batch.
#[derive(Debug)]
pub struct BatchReport {
    /// Who made the call.
    pub actor: Actor,
    /// One outcome per step, in order.
    pub steps: Vec<Result<Value>>,
    /// The undo id of the whole batch, if any step can be undone.
    pub undo: Option<String>,
}

impl<S: 'static> Dispatcher<S> {
    /// `cmd.batch`: the whole batch is one undo step of the actor, in both modes.
    ///
    /// # Errors
    /// Atomic mode only: `ATL-CMD-0010` naming the failing step (nothing was changed), or
    /// `ATL-CMD-0014` if undoing an earlier step failed. Best-effort mode reports per step.
    pub fn batch(
        &mut self,
        state: &mut S,
        actor: &Actor,
        steps: &[Step],
        mode: BatchMode,
        approved: bool,
    ) -> Result<BatchReport> {
        self.begin(state, actor);
        match mode {
            BatchMode::Atomic => self.atomic(state, actor, steps, approved),
            BatchMode::BestEffort => Ok(self.best_effort(state, actor, steps, approved)),
        }
    }

    fn check_step(&self, actor: &Actor, step: &Step, approved: bool, atomic: bool) -> Result<()> {
        let entry = self.admit(actor, &step.command, approved)?;
        entry
            .spec
            .args
            .validate(&step.args)
            .map_err(|reason| err!(BAD_ARGUMENTS, id = step.command, reason = reason))?;
        if atomic && entry.spec.tier != Tier::Read && !entry.spec.undoable {
            return Err(err!(NOT_ATOMIC, id = step.command));
        }
        Ok(())
    }

    fn atomic(
        &mut self,
        state: &mut S,
        actor: &Actor,
        steps: &[Step],
        approved: bool,
    ) -> Result<BatchReport> {
        let first = self.audit().back().map_or(0, |l| l.seq) + 1;
        for (i, step) in steps.iter().enumerate() {
            if let Err(error) = self.check_step(actor, step, approved, true) {
                self.note(
                    actor,
                    &step.command,
                    AuditOutcome::Failed(error.code()),
                    None,
                    Some(first),
                );
                return Err(failed(i, &step.command, &error));
            }
        }
        let mut values = Vec::new();
        let mut inverses: Vec<Inverse<S>> = Vec::new();
        for (i, step) in steps.iter().enumerate() {
            let run = self
                .admit(actor, &step.command, approved)
                .and_then(|entry| execute(entry, state, &step.args));
            match run {
                Ok((value, inverse)) => {
                    self.note(actor, &step.command, AuditOutcome::Done, None, Some(first));
                    values.push(Ok(value));
                    inverses.extend(inverse);
                }
                Err(error) => {
                    self.note(
                        actor,
                        &step.command,
                        AuditOutcome::Failed(error.code()),
                        None,
                        Some(first),
                    );
                    return Err(self.roll_back(
                        state,
                        actor,
                        inverses,
                        i,
                        &step.command,
                        &error,
                        first,
                    ));
                }
            }
        }
        let undo = (!inverses.is_empty()).then(|| self.push_undo(actor, Inverse::join(inverses)));
        Ok(BatchReport {
            actor: actor.clone(),
            steps: values,
            undo,
        })
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "one private call site; a struct would only rename the arguments"
    )]
    fn roll_back(
        &mut self,
        state: &mut S,
        actor: &Actor,
        inverses: Vec<Inverse<S>>,
        step: usize,
        id: &str,
        cause: &AtlasError,
        batch: u64,
    ) -> AtlasError {
        let undone = Inverse::join(inverses).apply(state);
        let outcome = match &undone {
            Ok(()) => AuditOutcome::Done,
            Err(e) => AuditOutcome::Failed(e.code()),
        };
        self.note(actor, "batch.rollback", outcome, None, Some(batch));
        match undone {
            Ok(()) => failed(step, id, cause),
            Err(e) => err!(ROLLBACK_FAILED, step = step, reason = e),
        }
    }

    fn best_effort(
        &mut self,
        state: &mut S,
        actor: &Actor,
        steps: &[Step],
        approved: bool,
    ) -> BatchReport {
        let first = self.audit().back().map_or(0, |l| l.seq) + 1;
        let mut outcomes = Vec::new();
        let mut inverses: Vec<Inverse<S>> = Vec::new();
        for step in steps {
            let run = self
                .check_step(actor, step, approved, false)
                .and_then(|()| self.admit(actor, &step.command, approved))
                .and_then(|entry| execute(entry, state, &step.args));
            match run {
                Ok((value, inverse)) => {
                    self.note(actor, &step.command, AuditOutcome::Done, None, Some(first));
                    outcomes.push(Ok(value));
                    inverses.extend(inverse);
                }
                Err(error) => {
                    self.note(
                        actor,
                        &step.command,
                        AuditOutcome::Failed(error.code()),
                        None,
                        Some(first),
                    );
                    outcomes.push(Err(error));
                }
            }
        }
        let undo = (!inverses.is_empty()).then(|| self.push_undo(actor, Inverse::join(inverses)));
        BatchReport {
            actor: actor.clone(),
            steps: outcomes,
            undo,
        }
    }
}

fn failed(step: usize, id: &str, cause: &AtlasError) -> AtlasError {
    err!(BATCH_FAILED, step = step, id = id, reason = cause)
}
