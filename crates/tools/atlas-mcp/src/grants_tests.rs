//! Grants from the project file, approval of dangerous commands by a person, the audit of
//! refusals made before the dispatcher, and a reconnecting client that keeps its actor
//! (L-mcp-03, L-mcp-04, L-mcp-05, L-mcp-09).

use std::cell::RefCell;
use std::rc::Rc;

use atlas_command::{AuditOutcome, CommandSpec, Done, Registry, Schema, Tier};
use atlas_project::{register, ProjectHost};
use atlas_reflect::Value;

use crate::cmd_tools::CmdTools;
use crate::cmd_tools_tests::{call, code_of, is_error, str_of, structured};
use crate::server::Server;
use crate::test_support::TempTree;
use crate::Json;

fn init(client: &str, id: Option<&str>) -> String {
    let id = id.map_or(String::new(), |id| format!(r#","clientId":"{id}""#));
    format!(
        r#"{{"jsonrpc":"2.0","id":0,"method":"initialize","params":{{"protocolVersion":"2025-06-18","capabilities":{{}},"clientInfo":{{"name":"{client}","version":"1"{id}}}}}}}"#
    )
}

fn connect(tools: CmdTools, client: &str, id: Option<&str>) -> Server<CmdTools> {
    let mut server = Server::new(tools);
    server
        .handle_line(&init(client, id))
        .expect("an initialize reply");
    server
}

fn run(server: &mut Server<CmdTools>, command: &str, args: &str) -> Json {
    call(
        server,
        "cmd.run",
        &format!(r#"{{"command":"{command}","args":{args}}}"#),
    )
}

fn project() -> TempTree {
    let t = TempTree::new();
    atlas_project::create_project(t.path()).unwrap();
    t
}

/// The project commands plus a dangerous one that changes nothing.
fn with_wipe() -> Registry<ProjectHost> {
    let mut registry = Registry::new();
    register(&mut registry).unwrap();
    let spec = CommandSpec::new(
        "demo.wipe",
        "Delete every file of the demo",
        Tier::Dangerous,
        Schema::Object(vec![]),
        Schema::Bool,
        Value::Struct(vec![]),
    )
    .remote();
    registry
        .register(spec, |_, _| Ok(Done::new(Value::Bool(true))))
        .unwrap();
    registry
}

#[test]
fn a_call_without_its_grant_is_refused_with_the_missing_grant() {
    let t = project();
    t.file(
        ".atlas/mcp-grants.atl",
        "//! atlas mcp_grants 1\n{ default: [\"read\"], actors: [ { id: \"mcp-trusted\", tiers: [\"read\", \"edit\"] } ] }\n",
    );
    let tools = CmdTools::new(t.path(), CmdTools::agent_grants()).unwrap();
    let mut other = connect(tools.connect().unwrap(), "stranger", None);
    let mut trusted = connect(tools, "trusted", None);
    assert!(!is_error(&run(
        &mut other,
        "project.open",
        r#"{"path":"."}"#
    )));

    // The file reduces the edit tier of the command line for everyone but the named actor.
    let refused = run(&mut other, "project.save", "{}");
    assert!(is_error(&refused), "{refused:?}");
    assert_eq!(code_of(&refused), "ATL-CMD-0005");
    assert_eq!(str_of(structured(&refused), "missing_grant"), "edit");
    assert!(!is_error(&run(&mut trusted, "project.save", "{}")));

    // A file never raises: run stays refused although the file names it.
    let t2 = project();
    t2.file(
        ".atlas/mcp-grants.atl",
        "//! atlas mcp_grants 1\n{ default: [\"read\", \"edit\", \"run\", \"dangerous\"] }\n",
    );
    let tools = CmdTools::with_registry(t2.path(), with_wipe(), CmdTools::agent_grants()).unwrap();
    let mut server = connect(tools, "agent", None);
    let refused = run(&mut server, "demo.wipe", "{}");
    assert_eq!(str_of(structured(&refused), "missing_grant"), "dangerous");

    // A damaged file stops the server instead of serving with unknown grants.
    let t3 = project();
    t3.file(
        ".atlas/mcp-grants.atl",
        "//! atlas mcp_grants 1\n{ default: [\"root\"] }\n",
    );
    let error = CmdTools::new(t3.path(), CmdTools::agent_grants())
        .err()
        .unwrap();
    assert_eq!(error.code().to_string(), "ATL-PROJECT-0029");
}

fn dangerous_grants() -> atlas_command::Grants {
    CmdTools::agent_grants().with(Tier::Dangerous)
}

#[test]
fn a_dangerous_command_waits_for_approval() {
    let t = project();
    let asked: Rc<RefCell<Vec<String>>> = Rc::default();
    let answer: Rc<RefCell<Option<String>>> = Rc::default();
    let (log, reply) = (Rc::clone(&asked), Rc::clone(&answer));
    let tools = CmdTools::with_registry(t.path(), with_wipe(), dangerous_grants())
        .unwrap()
        .with_approver(move |actor, command| {
            log.borrow_mut().push(format!("{actor} {command}"));
            reply.borrow().clone()
        });
    let mut server = connect(tools, "agent", None);

    // The person says no (or does not answer): the call is refused and names the approval.
    let refused = run(&mut server, "demo.wipe", "{}");
    assert_eq!(code_of(&refused), "ATL-CMD-0006");
    assert_eq!(
        str_of(structured(&refused), "missing_approval"),
        "demo.wipe"
    );
    assert_eq!(asked.borrow().as_slice(), ["agent:mcp-agent demo.wipe"]);

    // A read command never asks.
    run(&mut server, "project.state", "{}");
    assert_eq!(asked.borrow().len(), 1);

    // The person approves this use.
    *answer.borrow_mut() = Some("person:owner".into());
    let done = run(&mut server, "demo.wipe", "{}");
    assert!(!is_error(&done), "{done:?}");
    assert_eq!(asked.borrow().len(), 2);

    // Without the dangerous grant the person is not asked at all.
    let t2 = project();
    let calls: Rc<RefCell<u32>> = Rc::default();
    let count = Rc::clone(&calls);
    let tools = CmdTools::with_registry(t2.path(), with_wipe(), CmdTools::agent_grants())
        .unwrap()
        .with_approver(move |_, _| {
            *count.borrow_mut() += 1;
            Some("person:owner".into())
        });
    let mut server = connect(tools, "agent", None);
    assert_eq!(
        code_of(&run(&mut server, "demo.wipe", "{}")),
        "ATL-CMD-0005"
    );
    assert_eq!(*calls.borrow(), 0);
}

#[test]
fn approval_is_in_the_audit_log() {
    let t = project();
    let tools = CmdTools::with_registry(t.path(), with_wipe(), dangerous_grants())
        .unwrap()
        .approve_at_start(&["demo.wipe".to_owned()]);
    let mut server = connect(tools, "agent", None);
    assert!(!is_error(&run(&mut server, "demo.wipe", "{}")));
    assert!(!is_error(&run(&mut server, "project.state", "{}")));
    let audit = server.tools().audit();
    let wipe = audit.iter().find(|l| l.command == "demo.wipe").unwrap();
    assert_eq!(wipe.outcome, AuditOutcome::Done);
    assert_eq!(
        wipe.approval.as_deref(),
        Some("person:launcher (--approve)")
    );
    let state = audit.iter().find(|l| l.command == "project.state").unwrap();
    assert_eq!(state.approval, None);

    // Approved at start for one command only: another dangerous command still waits.
    let t2 = project();
    let tools = CmdTools::with_registry(t2.path(), with_wipe(), dangerous_grants())
        .unwrap()
        .approve_at_start(&["demo.other".to_owned()]);
    let mut server = connect(tools, "agent", None);
    assert_eq!(
        code_of(&run(&mut server, "demo.wipe", "{}")),
        "ATL-CMD-0006"
    );
    let audit = server.tools().audit();
    let line = audit.last().unwrap();
    assert_eq!(line.outcome.code_text(), Some("ATL-CMD-0006".to_owned()));
    assert_eq!(line.approval, None);
}

#[test]
fn refusals_before_the_dispatcher_are_audited() {
    let t = project();
    let tools = CmdTools::new(t.path(), CmdTools::agent_grants()).unwrap();
    let mut server = connect(tools, "agent", None);
    // Bad JSON, a message that is not a request, an unknown tool, a bad tool argument, a
    // project.open of another folder.
    assert!(server.handle_line("{broken").is_some());
    assert!(server.handle_line(r#"{"jsonrpc":"2.0","id":3}"#).is_some());
    let reply = server
        .handle_line(r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"nope.tool","arguments":{}}}"#)
        .unwrap();
    assert!(reply.contains("ATL-MCP-0011"), "{reply}");
    let bad = call(&mut server, "cmd.run", r#"{"command":5}"#);
    assert_eq!(code_of(&bad), "ATL-MCP-0007");
    let other = run(&mut server, "project.open", r#"{"path":".."}"#);
    assert_eq!(code_of(&other), "ATL-MCP-0009");

    let audit = server.tools().audit();
    let seen: Vec<(String, Option<String>)> = audit
        .iter()
        .map(|l| (l.command.clone(), l.outcome.code_text()))
        .collect();
    let want = |command: &str, code: &str| (command.to_owned(), Some(code.to_owned()));
    assert_eq!(
        seen,
        vec![
            want("(message)", "ATL-MCP-0001"),
            want("(message)", "ATL-MCP-0010"),
            want("nope.tool", "ATL-MCP-0011"),
            want("cmd.run", "ATL-MCP-0007"),
            want("project.open", "ATL-MCP-0009"),
        ]
    );
    assert!(audit
        .iter()
        .all(|l| l.actor.to_string() == "agent:mcp-agent"));
}

#[test]
fn a_reconnecting_client_keeps_its_actor() {
    let t = project();
    let tools = CmdTools::new(t.path(), CmdTools::agent_grants())
        .unwrap()
        .without_autosave();
    let mut first = connect(tools.connect().unwrap(), "editor-bot", Some("c-41"));
    let hello = call(
        &mut first,
        "client.hello",
        r#"{"label":"lights","task":"lighting"}"#,
    );
    assert_eq!(str_of(structured(&hello), "actor"), "agent:mcp-lights");
    assert!(!is_error(&run(
        &mut first,
        "project.open",
        r#"{"path":"."}"#
    )));
    let opened = run(&mut first, "scene.open", "{}");
    assert!(!is_error(&opened), "{opened:?}");
    let made = run(&mut first, "scene.entity.create", r#"{"name":"Lamp"}"#);
    assert!(!is_error(&made), "{made:?}");
    let undo = str_of(structured(&made), "undo").to_owned();
    drop(first);

    // The same client id comes back: same actor, label and task, and its undo stack.
    let mut again = connect(tools.connect().unwrap(), "editor-bot", Some("c-41"));
    let hello = call(&mut again, "client.hello", r#"{"label":"other"}"#);
    assert_eq!(str_of(structured(&hello), "actor"), "agent:mcp-lights");
    let undone = call(&mut again, "cmd.undo", &format!(r#"{{"undo":"{undo}"}}"#));
    assert!(!is_error(&undone), "{undone:?}");

    // Another id, or none, is a new actor.
    let mut stranger = connect(tools.connect().unwrap(), "editor-bot", Some("c-42"));
    let hello = call(&mut stranger, "client.hello", r#"{"label":"lights"}"#);
    assert_eq!(str_of(structured(&hello), "actor"), "agent:mcp-lights-2");
    let mut nameless = connect(tools.connect().unwrap(), "editor-bot", None);
    let hello = call(&mut nameless, "client.hello", r#"{"label":"lights"}"#);
    assert_eq!(str_of(structured(&hello), "actor"), "agent:mcp-lights-3");
}
