//! Running commands: checks, audit, per-actor undo.

use std::collections::{BTreeMap, VecDeque};

use atlas_core::{err, ErrorCode, Result};
use atlas_reflect::Value;

use crate::actor::Actor;
use crate::errors::{
    APPROVAL_REQUIRED, BAD_ARGUMENTS, BAD_RESULT, MISSING_INVERSE, NEEDS_EDITOR, TIER_DENIED,
    UNKNOWN_COMMAND, UNKNOWN_UNDO,
};
use crate::spec::{Entry, Grants, Host, Inverse, Registry, Tier};

/// The most audit lines kept; the oldest are dropped.
const MAX_AUDIT: usize = 10_000; // fixed: memory bound for a long session
/// The most undo steps kept per actor; the oldest are dropped.
const MAX_UNDO: usize = 1_000; // fixed: memory bound for a long session

/// The kind of process that hosts the commands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostKind {
    /// No editor: `editor` commands are unavailable.
    Headless,
    /// Inside the editor.
    Editor,
}

/// One `cmd.run` call.
#[derive(Clone, Debug)]
pub struct Request {
    /// Command id.
    pub command: String,
    /// Arguments.
    pub args: Value,
    /// Check everything but change nothing: the grants, the arguments' schema and the
    /// registry's dry-run check ([`Registry::on_dry_run`](crate::Registry::on_dry_run)).
    pub dry_run: bool,
    /// The person approved this single use (needed by dangerous commands).
    pub approved: bool,
    /// Who approved it (`person:ana`, `person:launcher (--approve)`); the audit line keeps it.
    pub approval: Option<String>,
}

impl Request {
    /// A plain call.
    #[must_use]
    pub fn new(command: &str, args: Value) -> Self {
        Self {
            command: command.to_owned(),
            args,
            dry_run: false,
            approved: false,
            approval: None,
        }
    }

    /// The same call approved for this single use by `who`, which the audit log records.
    #[must_use]
    pub fn approved_by(mut self, who: &str) -> Self {
        self.approved = true;
        self.approval = Some(who.to_owned());
        self
    }
}

/// The answer to a call.
#[derive(Clone, Debug, PartialEq)]
pub struct RunResult {
    /// Who made the call.
    pub actor: Actor,
    /// The command.
    pub command: String,
    /// The result (null for a dry run).
    pub value: Value,
    /// The undo id of the actor, such as `u41`, if the call can be undone.
    pub undo: Option<String>,
    /// Whether nothing was done.
    pub dry_run: bool,
}

/// How an audited call ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuditOutcome {
    /// Done.
    Done,
    /// Checked only.
    DryRun,
    /// Refused or failed with this code.
    Failed(ErrorCode),
}

impl AuditOutcome {
    /// The code of a refusal or failure as text (`ATL-CMD-0005`), `None` otherwise.
    #[must_use]
    pub fn code_text(&self) -> Option<String> {
        match self {
            Self::Failed(code) => Some(code.to_string()),
            Self::Done | Self::DryRun => None,
        }
    }
}

/// One line of the audit log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuditLine {
    /// Position in the log, from 1; never reused.
    pub seq: u64,
    /// Who.
    pub actor: Actor,
    /// Which command (`undo` and `batch.rollback` are the two internal ones).
    pub command: String,
    /// How it ended.
    pub outcome: AuditOutcome,
    /// The undo id it created, if any.
    pub undo: Option<String>,
    /// The batch it belonged to (the `seq` of the batch's first line).
    pub batch: Option<u64>,
    /// Who approved the call, when it came with an approval (a dangerous command).
    pub approval: Option<String>,
}

pub(crate) struct UndoStep<S> {
    n: u64,
    inverse: Inverse<S>,
}

pub(crate) struct ActorLog<S> {
    next: u64,
    stack: Vec<UndoStep<S>>,
}

/// Runs the commands of a registry for actors, with grants, audit and undo.
pub struct Dispatcher<S> {
    pub(crate) registry: Registry<S>,
    pub(crate) host: HostKind,
    default_grants: Grants,
    grants: BTreeMap<Actor, Grants>,
    audit: VecDeque<AuditLine>,
    seq: u64,
    logs: BTreeMap<Actor, ActorLog<S>>,
    most_audit: usize,
    most_undo: usize,
}

impl<S> Dispatcher<S> {
    /// A dispatcher where every actor can only read until granted more.
    #[must_use]
    pub fn new(registry: Registry<S>, host: HostKind) -> Self {
        Self {
            registry,
            host,
            default_grants: Grants::read_only(),
            grants: BTreeMap::new(),
            audit: VecDeque::new(),
            seq: 0,
            logs: BTreeMap::new(),
            most_audit: MAX_AUDIT,
            most_undo: MAX_UNDO,
        }
    }

    /// Keeps at most this many audit lines and undo steps of each actor, instead of the 10 000
    /// and 1 000 of a long session.
    pub fn set_kept(&mut self, audit: usize, undo: usize) {
        self.most_audit = audit;
        self.most_undo = undo;
        self.audit.drain(..self.audit.len().saturating_sub(audit));
        for log in self.logs.values_mut() {
            log.stack.drain(..log.stack.len().saturating_sub(undo));
        }
    }

    /// Forgets the grants and the undo steps of an actor that will not call again; its audit
    /// lines stay.
    pub fn forget(&mut self, actor: &Actor) {
        self.grants.remove(actor);
        self.logs.remove(actor);
    }

    /// Sets what actors without their own grants may do.
    pub fn set_default_grants(&mut self, grants: Grants) {
        self.default_grants = grants;
    }

    /// Sets the grants of one actor (they apply to the next call).
    pub fn set_grants(&mut self, actor: &Actor, grants: Grants) {
        self.grants.insert(actor.clone(), grants);
    }

    /// The grants of an actor.
    #[must_use]
    pub fn grants_of(&self, actor: &Actor) -> Grants {
        self.grants
            .get(actor)
            .copied()
            .unwrap_or(self.default_grants)
    }

    /// The declaration of a registered command.
    #[must_use]
    pub fn spec(&self, id: &str) -> Option<&crate::spec::CommandSpec> {
        self.registry.spec(id)
    }

    /// Every declaration, by id.
    pub fn specs(&self) -> impl Iterator<Item = &crate::spec::CommandSpec> {
        self.registry.specs()
    }

    /// The audit log, oldest first.
    #[must_use]
    pub fn audit(&self) -> &VecDeque<AuditLine> {
        &self.audit
    }

    /// `cmd.run`: one call is one undo step.
    ///
    /// # Errors
    /// `ATL-CMD-0001` unknown id, `0007` needs the editor, `0005` tier not granted, `0006` approval
    /// missing, `0004` bad arguments, `0008` bad result, `0009` missing inverse, or the error of
    /// the command itself.
    pub fn run(&mut self, state: &mut S, actor: &Actor, request: &Request) -> Result<RunResult> {
        self.begin(state, actor);
        let outcome = self.run_inner(state, actor, request);
        let result = match outcome {
            Ok((value, inverse)) => {
                let undo = inverse.map(|inv| self.push_undo(actor, inv));
                let dry_run = request.dry_run;
                let done = if dry_run {
                    AuditOutcome::DryRun
                } else {
                    AuditOutcome::Done
                };
                self.note(actor, &request.command, done, undo.clone(), None);
                Ok(RunResult {
                    actor: actor.clone(),
                    command: request.command.clone(),
                    value,
                    undo,
                    dry_run,
                })
            }
            Err(error) => {
                self.note(
                    actor,
                    &request.command,
                    AuditOutcome::Failed(error.code()),
                    None,
                    None,
                );
                Err(error)
            }
        };
        if let Some(line) = self.audit.back_mut() {
            line.approval.clone_from(&request.approval);
        }
        result
    }

    /// Records a call refused before it reached the dispatcher (bad JSON, an unknown tool, a
    /// bad tool argument, a folder outside the project), so the audit log has every refusal.
    /// Returns the line's `seq`.
    pub fn refused(&mut self, actor: &Actor, command: &str, code: ErrorCode) -> u64 {
        self.note(actor, command, AuditOutcome::Failed(code), None, None)
    }

    fn run_inner(
        &self,
        state: &mut S,
        actor: &Actor,
        request: &Request,
    ) -> Result<(Value, Option<Inverse<S>>)> {
        let entry = self.admit(actor, &request.command, request.approved)?;
        entry
            .spec
            .args
            .validate(&request.args)
            .map_err(|reason| err!(BAD_ARGUMENTS, id = request.command, reason = reason))?;
        if request.dry_run {
            if let Some(check) = self.registry.dry_run_hook {
                check(state, &entry.spec, &request.args)?;
            }
            return Ok((Value::Null, None));
        }
        execute(entry, state, &request.args)
    }

    /// Looks the command up and applies host, tier and approval rules.
    pub(crate) fn admit(&self, actor: &Actor, id: &str, approved: bool) -> Result<&Entry<S>> {
        let entry = self
            .registry
            .entries
            .get(id)
            .ok_or_else(|| err!(UNKNOWN_COMMAND, id = id))?;
        let spec = &entry.spec;
        if spec.host == Host::Editor && self.host == HostKind::Headless {
            return Err(err!(NEEDS_EDITOR, id = id));
        }
        if !self.grants_of(actor).allows(spec.tier) {
            return Err(err!(
                TIER_DENIED,
                id = id,
                tier = spec.tier.name(),
                actor = actor
            ));
        }
        if spec.tier == Tier::Dangerous && !approved {
            return Err(err!(APPROVAL_REQUIRED, id = id));
        }
        Ok(entry)
    }

    /// Tells the state who is calling, if the registry has a hook.
    pub(crate) fn begin(&self, state: &mut S, actor: &Actor) {
        if let Some(hook) = self.registry.actor_hook {
            hook(state, actor);
        }
    }

    pub(crate) fn push_undo(&mut self, actor: &Actor, inverse: Inverse<S>) -> String {
        let log = self.logs.entry(actor.clone()).or_insert(ActorLog {
            next: 1,
            stack: Vec::new(),
        });
        let n = log.next;
        log.next += 1;
        log.stack.push(UndoStep { n, inverse });
        if log.stack.len() > self.most_undo {
            log.stack.remove(0);
        }
        format!("u{n}")
    }

    pub(crate) fn note(
        &mut self,
        actor: &Actor,
        command: &str,
        outcome: AuditOutcome,
        undo: Option<String>,
        batch: Option<u64>,
    ) -> u64 {
        self.seq += 1;
        self.audit.push_back(AuditLine {
            seq: self.seq,
            actor: actor.clone(),
            command: command.to_owned(),
            outcome,
            undo,
            batch,
            approval: None,
        });
        if self.audit.len() > self.most_audit {
            self.audit.pop_front();
        }
        self.seq
    }

    /// Undoes the latest step of `actor`; `undo_id` (such as `u41`) must name it.
    ///
    /// # Errors
    /// `ATL-CMD-0005` without the edit grant, `ATL-CMD-0011` if the id is not the actor's latest
    /// step, or the error of the inverse.
    pub fn undo(&mut self, state: &mut S, actor: &Actor, undo_id: &str) -> Result<()> {
        self.begin(state, actor);
        let result = self.undo_inner(state, actor, undo_id);
        let outcome = match &result {
            Ok(()) => AuditOutcome::Done,
            Err(error) => AuditOutcome::Failed(error.code()),
        };
        self.note(actor, "undo", outcome, None, None);
        result
    }

    fn undo_inner(&mut self, state: &mut S, actor: &Actor, undo_id: &str) -> Result<()> {
        if !self.grants_of(actor).allows(Tier::Edit) {
            return Err(err!(
                TIER_DENIED,
                id = "undo",
                tier = Tier::Edit.name(),
                actor = actor
            ));
        }
        let refuse =
            |reason: &str| err!(UNKNOWN_UNDO, actor = actor, undo = undo_id, reason = reason);
        let Some(log) = self.logs.get_mut(actor) else {
            return Err(refuse("it has no undo steps"));
        };
        let Some(latest) = log.stack.last().map(|s| s.n) else {
            return Err(refuse("it has no undo steps"));
        };
        if undo_id != format!("u{latest}") {
            return Err(refuse(&format!("the latest step is `u{latest}`")));
        }
        // A refusal the inverse can foresee leaves the step where it is.
        if let Some(step) = log.stack.last() {
            step.inverse.probe(state)?;
        }
        let Some(step) = log.stack.pop() else {
            return Err(refuse("it has no undo steps"));
        };
        step.inverse.apply(state)
    }

    /// The id of the step `actor` can undo now, such as `u41`.
    #[must_use]
    pub fn latest_undo(&self, actor: &Actor) -> Option<String> {
        let step = self.logs.get(actor)?.stack.last()?;
        Some(format!("u{}", step.n))
    }
}

/// Runs the handler and checks the result against its schema.
pub(crate) fn execute<S>(
    entry: &Entry<S>,
    state: &mut S,
    args: &Value,
) -> Result<(Value, Option<Inverse<S>>)> {
    let id = &entry.spec.id;
    let done = (entry.handler)(state, args)?;
    if let Err(reason) = entry.spec.result.validate(&done.value) {
        if let Some(inverse) = done.inverse {
            // The command is defective; put the state back as far as it can.
            let _ = inverse.apply(state);
        }
        return Err(err!(BAD_RESULT, id = id, reason = reason));
    }
    if entry.spec.undoable && done.inverse.is_none() {
        return Err(err!(MISSING_INVERSE, id = id));
    }
    Ok((done.value, done.inverse))
}
