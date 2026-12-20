//! Tier keys, approvals in the audit log, and refusals recorded before the dispatcher.

use atlas_core::ErrorCode;

use crate::errors::{APPROVAL_REQUIRED, UNKNOWN_COMMAND};
use crate::test_support::{add, bot, dispatcher, empty, Doc};
use crate::{AuditOutcome, Grants, Request, Tier};

#[test]
fn tier_keys_round_trip_and_unknown_keys_are_none() {
    let keys: Vec<&str> = Tier::ALL.iter().map(|t| t.key()).collect();
    assert_eq!(keys, ["read", "edit", "run", "dangerous"]);
    for tier in Tier::ALL {
        assert_eq!(Tier::from_key(tier.key()), Some(tier));
    }
    for bad in ["", "Read", "build and run", "root"] {
        assert_eq!(Tier::from_key(bad), None, "{bad}");
    }
}

#[test]
fn an_approved_call_names_its_approver_in_the_audit_log() {
    let mut commands = dispatcher(Grants::all());
    let mut doc = Doc::default();
    let refused = commands.run(&mut doc, &bot(), &Request::new("doc.wipe", empty()));
    assert_eq!(
        refused.err().map(|e| e.code()),
        Some(APPROVAL_REQUIRED.code)
    );
    commands.run(&mut doc, &bot(), &add("x")).unwrap();
    let approved = Request::new("doc.wipe", empty()).approved_by("person:ana");
    assert!(approved.approved);
    commands.run(&mut doc, &bot(), &approved).unwrap();
    let approvals: Vec<Option<&str>> = commands
        .audit()
        .iter()
        .map(|l| l.approval.as_deref())
        .collect();
    assert_eq!(approvals, [None, None, Some("person:ana")]);
    let last = commands.audit().back().unwrap();
    assert_eq!(
        (last.command.as_str(), last.outcome),
        ("doc.wipe", AuditOutcome::Done)
    );
    assert_eq!(last.outcome.code_text(), None);
    // A refused approved call keeps the approver too.
    let mut reader = dispatcher(Grants::read_only());
    let _ = reader.run(
        &mut doc,
        &bot(),
        &Request::new("doc.wipe", empty()).approved_by("p"),
    );
    assert_eq!(
        reader.audit().back().unwrap().approval.as_deref(),
        Some("p")
    );
}

#[test]
fn a_refusal_before_the_dispatcher_is_one_audit_line() {
    let mut commands = dispatcher(Grants::read_only());
    let code: ErrorCode = UNKNOWN_COMMAND.code;
    assert_eq!(commands.refused(&bot(), "nope.tool", code), 1);
    let mut doc = Doc::default();
    let _ = commands.run(&mut doc, &bot(), &add("x"));
    assert_eq!(commands.refused(&bot(), "(message)", code), 3);
    let line = commands.audit().front().unwrap();
    assert_eq!(line.seq, 1);
    assert_eq!(line.actor, bot());
    assert_eq!(line.command, "nope.tool");
    assert_eq!(line.outcome, AuditOutcome::Failed(code));
    assert_eq!(line.outcome.code_text().as_deref(), Some("ATL-CMD-0001"));
    assert_eq!(
        (line.undo.clone(), line.batch, line.approval.clone()),
        (None, None, None)
    );
    assert_eq!(AuditOutcome::DryRun.code_text(), None);
}
