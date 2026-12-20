//! The tool list of the command server: `cmd.find`, `cmd.run`, `cmd.batch`, `cmd.undo`,
//! `cmd.redo` and `client.hello` (moved out of `cmd_tools.rs` to keep it under the size budget).

use crate::cmd_json::tier_key;
use crate::docs_tools::{property, schema, ToolSpec};
use crate::json_util::{obj, text};
use crate::Json;
use atlas_command::Tier;

fn step_schema() -> Json {
    obj(vec![
        ("type", text("object")),
        (
            "properties",
            obj(vec![
                ("command", property("string", "Command id")),
                ("args", property("object", "Named arguments")),
            ]),
        ),
        ("required", Json::Array(vec![text("command")])),
    ])
}

/// A string argument that takes one of `choices` (a JSON Schema `enum`).
fn choice(description: &str, choices: &[&str]) -> Json {
    obj(vec![
        ("type", text("string")),
        (
            "enum",
            Json::Array(choices.iter().map(|c| text(*c)).collect()),
        ),
        ("description", text(description)),
    ])
}

/// The tools of [`crate::CmdTools`], in the order they are listed.
pub(crate) fn cmd_specs() -> Vec<ToolSpec> {
    let tiers = [Tier::Read, Tier::Edit, Tier::Run, Tier::Dangerous].map(tier_key);
    vec![
        ToolSpec {
            name: "cmd.find",
            writes: false,
            description: "Search the commands of the project by text and tier. Returns id, summary, tier and, at detail schema, the argument and result shapes.",
            input_schema: schema(
                vec![
                    ("query", property("string", "Words that must match the id or summary; empty lists all")),
                    ("tier", choice("Only this tier", &tiers)),
                    ("detail", choice("Default summary", &["names", "summary", "schema"])),
                    ("limit", property("integer", "Most hits, 1 to 100, default 10")),
                    ("presentation", property("boolean", "Add title_key, icon, shortcut, when and category where declared")),
                ],
                &[],
            ),
        },
        ToolSpec {
            name: "cmd.run",
            writes: true,
            description: "Run one command as an agent. A refused or failed call returns its ATL code and hint. Check the arguments with cmd.find detail schema.",
            input_schema: schema(
                vec![
                    ("command", property("string", "Command id, for example project.state")),
                    ("args", property("object", "Named arguments of the command")),
                    ("dry_run", property("boolean", "Check the grant, the arguments and the targets (open project, open scene, entities) and change nothing")),
                ],
                &["command"],
            ),
        },
        ToolSpec {
            name: "cmd.batch",
            writes: true,
            description: "Run commands in order. atomic (default): all or nothing, one undo step. best_effort: every step runs and each outcome is reported.",
            input_schema: schema(
                vec![
                    (
                        "steps",
                        obj(vec![
                            ("type", text("array")),
                            ("description", text("1 to 256 steps of {command, args}")),
                            ("items", step_schema()),
                        ]),
                    ),
                    ("mode", choice("Default atomic", &["atomic", "best_effort"])),
                ],
                &["steps"],
            ),
        },
        ToolSpec {
            name: "cmd.undo",
            writes: true,
            description: "Take back your latest step by its undo id (from a cmd.run or cmd.batch result). Each actor undoes only its own steps, latest first. Returns the new rev.",
            input_schema: schema(
                vec![("undo", property("string", "The undo id, for example u41"))],
                &["undo"],
            ),
        },
        ToolSpec {
            name: "cmd.redo",
            writes: true,
            description: "Apply again the step you undid last; a new edit of yours clears it. Returns a cmd.run result with its own undo id.",
            input_schema: schema(Vec::new(), &[]),
        },
        ToolSpec {
            name: "client.hello",
            writes: false,
            description: "Name yourself before your first command: your actor becomes mcp-<label>, unique in the session. Returns actor, label and task.",
            input_schema: schema(
                vec![
                    ("label", property("string", "A short name, for example level-design")),
                    ("task", property("string", "What you are working on")),
                ],
                &["label"],
            ),
        },
    ]
}
