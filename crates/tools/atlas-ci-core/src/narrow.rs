//! Narrower T1 selection when the root `Cargo.toml` or `Cargo.lock` changes
//! ([ci-pipeline](../../../../docs/design/foundations/ci-pipeline.md) section 5).
//!
//! A pure comparison of two pairs of texts (the base and the working tree). For every workspace
//! package the **resolved closure** is read from `Cargo.lock`: the package itself and everything
//! it reaches, each with its version, source, checksum and resolved dependency list. A package
//! whose closure differs is a root of the selection (its dependants join through the usual
//! closure of [`crate::select`]). The root manifest is compared table by table: only entries of
//! `[workspace.dependencies]` are placed (on the packages whose closure reaches that crate); every
//! other difference, and everything the comparison cannot explain, returns the reason for a full
//! run. Failing closed is the rule: an unparsable lock, an unknown table, an edge that matches no
//! entry, a removed member, a changed entry no package reaches.

use std::collections::{BTreeMap, BTreeSet};

/// One `[[package]]` of the lock file.
struct Entry {
    name: String,
    version: String,
    source: Option<String>,
    checksum: Option<String>,
    deps: Vec<String>,
}

/// The lock file read strictly: header lines and entries.
struct Lock {
    header: String,
    entries: Vec<Entry>,
}

/// A string value of the lock file, without escapes (cargo writes none for names and versions).
fn quoted(value: &str) -> Result<String, String> {
    let inner = value
        .strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .filter(|v| !v.contains('"') && !v.contains('\\'));
    inner
        .map(str::to_string)
        .ok_or_else(|| format!("Cargo.lock: cannot read the value {value}"))
}

fn finish(current: Option<Entry>, out: &mut Vec<Entry>) -> Result<(), String> {
    if let Some(entry) = current {
        if entry.name.is_empty() || entry.version.is_empty() {
            return Err("Cargo.lock: a package without name or version".to_string());
        }
        out.push(entry);
    }
    Ok(())
}

fn parse_lock(text: &str) -> Result<Lock, String> {
    let mut header = String::new();
    let mut entries = Vec::new();
    let mut current: Option<Entry> = None;
    let mut in_deps = false;
    let mut seen_deps = false;
    for line in text.lines() {
        let line = line.trim_end();
        if in_deps {
            if line == "]" {
                in_deps = false;
            } else if let Some(entry) = current.as_mut() {
                entry.deps.push(quoted(line.trim().trim_end_matches(','))?);
            }
            continue;
        }
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line == "[[package]]" {
            finish(current.take(), &mut entries)?;
            seen_deps = false;
            current = Some(Entry {
                name: String::new(),
                version: String::new(),
                source: None,
                checksum: None,
                deps: Vec::new(),
            });
            continue;
        }
        if line.starts_with('[') {
            return Err(format!("Cargo.lock: unexpected table {line}"));
        }
        let Some((key, value)) = line.split_once(" = ") else {
            return Err(format!("Cargo.lock: cannot read the line {line}"));
        };
        let Some(entry) = current.as_mut() else {
            header.push_str(line);
            header.push('\n');
            continue;
        };
        let repeated = match key {
            "name" => !entry.name.is_empty(),
            "version" => !entry.version.is_empty(),
            "source" => entry.source.is_some(),
            "checksum" => entry.checksum.is_some(),
            "dependencies" => seen_deps,
            _ => false,
        };
        if repeated {
            return Err(format!(
                "Cargo.lock: the key {key} is repeated in a package"
            ));
        }
        match key {
            "name" => entry.name = quoted(value)?,
            "version" => entry.version = quoted(value)?,
            "source" => entry.source = Some(quoted(value)?),
            "checksum" => entry.checksum = Some(quoted(value)?),
            "dependencies" if value == "[" => {
                in_deps = true;
                seen_deps = true;
            }
            _ => return Err(format!("Cargo.lock: unknown key {key} in a package")),
        }
    }
    if in_deps {
        return Err("Cargo.lock: a dependency list is not closed".to_string());
    }
    finish(current, &mut entries)?;
    Ok(Lock { header, entries })
}

/// The resolved graph of a lock file.
struct Graph {
    names: Vec<String>,
    /// Everything that identifies an entry's resolved content.
    prints: Vec<String>,
    edges: Vec<Vec<usize>>,
    /// Workspace members (entries without a source) by name.
    members: BTreeMap<String, usize>,
    header: String,
}

/// The entry a dependency string (`name`, `name version` or `name version (source)`) means.
fn resolve(entries: &[Entry], dep: &str, owner: &str) -> Result<usize, String> {
    let mut parts = dep.split(' ');
    let name = parts.next().unwrap_or("");
    let version = parts.next();
    let source = parts
        .next()
        .map(|s| s.trim_start_matches('(').trim_end_matches(')'));
    let hits: Vec<usize> = entries
        .iter()
        .enumerate()
        .filter(|(_, e)| {
            e.name == name
                && version.is_none_or(|v| e.version == v)
                && source.is_none_or(|s| e.source.as_deref() == Some(s))
        })
        .map(|(i, _)| i)
        .collect();
    match hits.as_slice() {
        [one] => Ok(*one),
        _ => Err(format!(
            "Cargo.lock: the edge '{dep}' of {owner} matches {} entries",
            hits.len()
        )),
    }
}

fn graph_of(text: &str) -> Result<Graph, String> {
    let lock = parse_lock(text)?;
    let keys: Vec<String> = lock
        .entries
        .iter()
        .map(|e| {
            format!(
                "{} {} {}",
                e.name,
                e.version,
                e.source.as_deref().unwrap_or("")
            )
        })
        .collect();
    let distinct: BTreeSet<&String> = keys.iter().collect();
    if distinct.len() != keys.len() {
        return Err("Cargo.lock: two entries with the same name, version and source".to_string());
    }
    let mut edges = Vec::new();
    let mut prints = Vec::new();
    for (i, entry) in lock.entries.iter().enumerate() {
        let mut out = Vec::new();
        for dep in &entry.deps {
            out.push(resolve(&lock.entries, dep, &entry.name)?);
        }
        let mut dep_keys: Vec<&str> = out.iter().map(|d| keys[*d].as_str()).collect();
        dep_keys.sort_unstable();
        prints.push(format!(
            "{}|{}|{}",
            keys[i],
            entry.checksum.as_deref().unwrap_or(""),
            dep_keys.join(",")
        ));
        edges.push(out);
    }
    let members = lock
        .entries
        .iter()
        .enumerate()
        .filter(|(_, e)| e.source.is_none())
        .map(|(i, e)| (e.name.clone(), i))
        .collect();
    Ok(Graph {
        names: lock.entries.iter().map(|e| e.name.clone()).collect(),
        prints,
        edges,
        members,
        header: lock.header,
    })
}

impl Graph {
    /// Every entry the member reaches, itself included.
    fn closure(&self, member: usize) -> BTreeSet<usize> {
        let mut seen = BTreeSet::new();
        let mut stack = vec![member];
        while let Some(i) = stack.pop() {
            if seen.insert(i) {
                stack.extend(self.edges[i].iter().copied());
            }
        }
        seen
    }

    fn prints_of(&self, member: usize) -> BTreeSet<&str> {
        self.closure(member)
            .into_iter()
            .map(|i| self.prints[i].as_str())
            .collect()
    }

    fn reaches_name(&self, member: usize, name: &str) -> bool {
        self.closure(member)
            .into_iter()
            .any(|i| self.names[i] == name)
    }
}

/// The part of a print that names the entry.
fn key_of(print: &str) -> &str {
    print.split('|').next().unwrap_or(print)
}

fn compare_locks(base: &Graph, new: &Graph) -> Result<BTreeMap<String, String>, String> {
    if base.header != new.header {
        return Err("Cargo.lock: the header (format version) changed".to_string());
    }
    if let Some(gone) = base.members.keys().find(|n| !new.members.contains_key(*n)) {
        return Err(format!("workspace member {gone} was removed"));
    }
    let mut roots = BTreeMap::new();
    let mut owned: BTreeSet<&str> = BTreeSet::new();
    for (name, &idx) in &new.members {
        let now = new.prints_of(idx);
        owned.extend(now.iter().copied());
        let Some(&was_idx) = base.members.get(name) else {
            roots.insert(name.clone(), "new workspace member".to_string());
            continue;
        };
        let was = base.prints_of(was_idx);
        owned.extend(was.iter().copied());
        if was != now {
            let mut diff: Vec<&str> = was.symmetric_difference(&now).map(|p| key_of(p)).collect();
            diff.dedup();
            diff.truncate(3);
            roots.insert(
                name.clone(),
                format!("resolved dependencies changed ({})", diff.join("; ")),
            );
        }
    }
    let all_base: BTreeSet<&str> = base.prints.iter().map(String::as_str).collect();
    let all_new: BTreeSet<&str> = new.prints.iter().map(String::as_str).collect();
    for print in all_base.symmetric_difference(&all_new) {
        if !owned.contains(print) {
            return Err(format!(
                "Cargo.lock entry {} changed and no workspace package reaches it",
                key_of(print)
            ));
        }
    }
    Ok(roots)
}

type Tables = BTreeMap<String, BTreeMap<String, String>>;

/// A bare key before the first `=`: letters, digits, `-`, `_` and `.`.
fn key_of_line(line: &str) -> Option<(&str, &str)> {
    let (key, value) = line.split_once('=')?;
    let key = key.trim();
    let bare = !key.is_empty()
        && key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    bare.then_some((key, value))
}

/// The root manifest as tables of normalised `key = value` text.
fn parse_tables(text: &str) -> Result<Tables, String> {
    let mut tables: Tables = BTreeMap::new();
    let mut table = String::new();
    let mut last: Option<String> = None;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            table = line
                .trim_matches(|c| c == '[' || c == ']')
                .trim()
                .to_string();
            if line.starts_with("[[") {
                table = format!("[[{table}]]");
            }
            tables.entry(table.clone()).or_default();
            last = None;
            continue;
        }
        let entry = tables.entry(table.clone()).or_default();
        let normal = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
        if let Some((key, value)) = key_of_line(line) {
            entry.insert(key.to_string(), normal(value));
            last = Some(key.to_string());
        } else if let Some(value) = last.as_ref().and_then(|k| entry.get_mut(k)) {
            value.push(' ');
            value.push_str(&normal(line));
        } else {
            return Err(format!("Cargo.toml: cannot read the line {line}"));
        }
    }
    Ok(tables)
}

/// The packages the changed entries of `[workspace.dependencies]` touch, or the reason for a full
/// run when anything else in the root manifest changed.
fn compare_manifests(
    base: &str,
    new: &str,
    graphs: [&Graph; 2],
) -> Result<BTreeMap<String, String>, String> {
    let (was, now) = (parse_tables(base)?, parse_tables(new)?);
    let empty = BTreeMap::new();
    let mut roots = BTreeMap::new();
    let headers: BTreeSet<&String> = was.keys().chain(now.keys()).collect();
    for header in headers {
        if was.get(header) == now.get(header) {
            continue;
        }
        if header != "workspace.dependencies" {
            let what = if header.is_empty() {
                "top-level keys".to_string()
            } else {
                format!("[{header}]")
            };
            return Err(format!("Cargo.toml {what} changed"));
        }
        let (a, b) = (
            was.get(header).unwrap_or(&empty),
            now.get(header).unwrap_or(&empty),
        );
        let keys: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
        for key in keys.into_iter().filter(|k| a.get(*k) != b.get(*k)) {
            for graph in graphs {
                for (member, &idx) in &graph.members {
                    if graph.reaches_name(idx, key) {
                        roots
                            .entry(member.clone())
                            .or_insert_with(|| format!("workspace dependency {key} changed"));
                    }
                }
            }
        }
    }
    Ok(roots)
}

/// The packages a change of the root manifest or the lock file touches, each with a reason, or
/// the reason a full run is needed.
///
/// # Errors
/// The reason the comparison cannot explain the whole difference.
pub fn narrow(
    base_lock: &str,
    new_lock: &str,
    base_manifest: &str,
    new_manifest: &str,
) -> Result<BTreeMap<String, String>, String> {
    let base = graph_of(base_lock)?;
    let new = graph_of(new_lock)?;
    let mut roots = compare_locks(&base, &new)?;
    for (name, why) in compare_manifests(base_manifest, new_manifest, [&base, &new])? {
        roots.entry(name).or_insert(why);
    }
    Ok(roots)
}
