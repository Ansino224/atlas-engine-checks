//! The MCP grants of a project: a file that may only **reduce** what the command line of the
//! MCP server grants (design mcp-headless-and-editor section 5.2; a project cloned from elsewhere
//! must not grant itself powers). Per actor id (`mcp-<label>`) a list of tiers, and a default for
//! every other actor; read is always granted.
//!
//! ```text
//! //! atlas mcp_grants 1
//! {
//!   default: ["read", "edit"],
//!   actors: [ { id: "mcp-claude-code", tiers: ["read", "edit", "run"] } ],
//! }
//! ```
//!
//! The server grants an actor what both its command line and this file allow
//! ([`Grants::intersect`]). Without the file, or without `default`, the file reduces nothing.

use std::collections::BTreeMap;
use std::path::Path;

use atlas_command::{Grants, Tier};
use atlas_core::{err, AtlasError, Result};
use atlas_format::{parse, to_text, Document, Limits};
use atlas_reflect::Value;

use crate::errors::{BAD_MCP_GRANTS, PROJECT_IO};

/// Where the grants file lives in a project.
pub const MCP_GRANTS_FILE: &str = ".atlas/mcp-grants.atl"; // fixed: the design's project file of MCP grants
/// The document type of the grants file.
const DOC_TYPE: &str = "mcp_grants"; // fixed: the header type of the grants file
/// The version of the grants file this build reads; a newer one is refused.
pub const MCP_GRANTS_VERSION: u32 = 1; // fixed: the grants schema; a change is a format upgrade

/// What a grants file allows: a default and the tiers of named actors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct McpGrants {
    /// The tiers of every actor the file does not name.
    pub default: Grants,
    /// The tiers of named actors, by actor id.
    pub actors: BTreeMap<String, Grants>,
}

impl Default for McpGrants {
    /// A file that reduces nothing.
    fn default() -> Self {
        Self {
            default: Grants::all(),
            actors: BTreeMap::new(),
        }
    }
}

impl McpGrants {
    /// The tiers the file allows the actor with this id.
    #[must_use]
    pub fn for_actor(&self, id: &str) -> Grants {
        self.actors.get(id).copied().unwrap_or(self.default)
    }
}

fn tiers(value: &Value, bad: &dyn Fn(&str, &str) -> AtlasError, key: &str) -> Result<Grants> {
    let Value::List(items) = value else {
        return Err(bad(key, "it must be a list of tiers"));
    };
    let mut grants = Grants::read_only();
    for (i, item) in items.iter().enumerate() {
        let tier = match item {
            Value::Str(name) => Tier::from_key(name),
            _ => None,
        };
        let Some(tier) = tier else {
            return Err(bad(
                &format!("{key}[{i}]"),
                "a tier is read, edit, run or dangerous",
            ));
        };
        grants = grants.with(tier);
    }
    Ok(grants)
}

fn fields<'a>(
    value: &'a Value,
    allowed: &[&str],
    prefix: &str,
    bad: &dyn Fn(&str, &str) -> AtlasError,
) -> Result<&'a [(String, Value)]> {
    let Value::Struct(fields) = value else {
        return Err(bad(prefix, "it must be a struct"));
    };
    if let Some((name, _)) = fields.iter().find(|(n, _)| !allowed.contains(&n.as_str())) {
        let key = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}.{name}")
        };
        return Err(bad(&key, "this field is not part of the grants file"));
    }
    Ok(fields)
}

/// The grants of the text `text` (read from `file`).
///
/// # Errors
/// The parse error of the document (`ATL-FORMAT-0007` when it is newer than this build);
/// `ATL-PROJECT-0029` naming the key for another document type, an unknown field, a tier that
/// does not exist, an actor without an id or tiers, or an actor named twice.
pub fn mcp_grants_of(file: &str, text: &str) -> Result<McpGrants> {
    let bad = |key: &str, reason: &str| -> AtlasError {
        err!(BAD_MCP_GRANTS, file = file, key = key, reason = reason)
    };
    let document = parse(file, text, &Limits::default())?;
    document.expect_version(file, MCP_GRANTS_VERSION)?;
    if document.header.doc_type != DOC_TYPE {
        return Err(bad("(header)", "the document type must be mcp_grants"));
    }
    let mut out = McpGrants::default();
    for (name, value) in fields(&document.value, &["default", "actors"], "", &bad)? {
        if name == "default" {
            out.default = tiers(value, &bad, "default")?;
            continue;
        }
        let Value::List(actors) = value else {
            return Err(bad("actors", "it must be a list of { id, tiers }"));
        };
        for (i, actor) in actors.iter().enumerate() {
            let at = format!("actors[{i}]");
            let fields = fields(actor, &["id", "tiers"], &at, &bad)?;
            let get = |n: &str| fields.iter().find(|(k, _)| k == n).map(|(_, v)| v);
            let Some(Value::Str(id)) = get("id") else {
                return Err(bad(&format!("{at}.id"), "an actor needs its id as text"));
            };
            if out.actors.contains_key(id) {
                return Err(bad(&format!("{at}.id"), "this actor is named twice"));
            }
            let Some(list) = get("tiers") else {
                return Err(bad(&format!("{at}.tiers"), "an actor needs its tiers"));
            };
            let grants = tiers(list, &bad, &format!("{at}.tiers"))?;
            out.actors.insert(id.clone(), grants);
        }
    }
    Ok(out)
}

fn tier_list(grants: Grants) -> Value {
    Value::List(
        Tier::ALL
            .into_iter()
            .filter(|t| grants.allows(*t))
            .map(|t| Value::Str(t.key().to_owned()))
            .collect(),
    )
}

/// The canonical text of `grants`.
///
/// # Errors
/// The error of the writer (never for grants in practice).
pub fn mcp_grants_text(grants: &McpGrants) -> Result<String> {
    let actors = grants
        .actors
        .iter()
        .map(|(id, g)| {
            Value::Struct(vec![
                ("id".to_owned(), Value::Str(id.clone())),
                ("tiers".to_owned(), tier_list(*g)),
            ])
        })
        .collect();
    let value = Value::Struct(vec![
        ("default".to_owned(), tier_list(grants.default)),
        ("actors".to_owned(), Value::List(actors)),
    ]);
    to_text(&Document::new(DOC_TYPE, MCP_GRANTS_VERSION, value))
}

/// The grants file of the project in `dir`, `None` when the project has none.
///
/// # Errors
/// `ATL-PROJECT-0005` when the file exists but cannot be read; the errors of [`mcp_grants_of`].
pub fn mcp_grants(dir: &Path) -> Result<Option<McpGrants>> {
    let path = dir.join(MCP_GRANTS_FILE);
    match std::fs::read_to_string(&path) {
        Ok(text) => mcp_grants_of(MCP_GRANTS_FILE, &text).map(Some),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(err!(
            PROJECT_IO,
            action = "read",
            path = path.display(),
            reason = e
        )),
    }
}
