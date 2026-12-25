//! A finished capture: events, summaries and the Chrome trace export.

use std::collections::BTreeMap;
use std::fmt::Write as _;

/// What an event is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EventKind {
    /// A timed zone.
    Zone {
        /// Duration in nanoseconds.
        duration_ns: u64,
    },
    /// A sample of a named counter.
    Counter {
        /// The sampled value.
        value: f64,
    },
    /// A frame or tick boundary.
    Frame,
}

/// One recorded event.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Event {
    /// Zone or counter name (`"frame"` for frame marks).
    pub name: &'static str,
    /// Recorder-assigned thread number (stable within a process).
    pub thread: u32,
    /// Start time in nanoseconds since the recorder's origin.
    pub start_ns: u64,
    /// Zones open around it on its thread (0 for an outermost zone).
    pub depth: u16,
    /// What happened.
    pub kind: EventKind,
}

/// Aggregate of all zones with one name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ZoneStat {
    /// Zone name.
    pub name: &'static str,
    /// Number of times it ran.
    pub count: u64,
    /// Total time in nanoseconds (nested zones are not subtracted).
    pub total_ns: u64,
    /// Longest single run in nanoseconds.
    pub max_ns: u64,
}

/// The zones with one path on one thread: a node of [`Trace::zone_tree`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ZoneNode {
    /// Recorder-assigned thread number.
    pub thread: u32,
    /// Zones above it (0 for an outermost zone).
    pub depth: u16,
    /// Zone name.
    pub name: &'static str,
    /// Names from the outermost zone down to this one, joined by `/`.
    pub path: String,
    /// Number of times it ran.
    pub count: u64,
    /// Total time in nanoseconds.
    pub total_ns: u64,
    /// Total time minus the time of the zones directly inside it.
    pub self_ns: u64,
}

/// Everything captured between `Capture::start` and `Capture::finish`.
#[derive(Clone, Debug, Default)]
pub struct Trace {
    events: Vec<Event>,
    dropped: u64,
    threads: Vec<(u32, String)>,
}

impl Trace {
    /// A trace of the given events (sorted here), dropped count and thread names; the
    /// recorder builds its traces with it, and so can a test or a tool that reads a capture.
    #[must_use]
    pub fn from_parts(mut events: Vec<Event>, dropped: u64, threads: Vec<(u32, String)>) -> Self {
        events.sort_by_key(|e| (e.start_ns, e.thread, e.depth));
        Self {
            events,
            dropped,
            threads,
        }
    }

    /// Adds the events of `other` (a later drain of the same capture).
    pub fn extend(&mut self, other: Trace) {
        let Trace {
            events,
            dropped,
            threads,
        } = other;
        self.events.extend(events);
        self.events.sort_by_key(|e| (e.start_ns, e.thread, e.depth));
        self.dropped += dropped;
        for (id, name) in threads {
            if !self.threads.iter().any(|(t, _)| *t == id) {
                self.threads.push((id, name));
            }
        }
        self.threads.sort_by_key(|(id, _)| *id);
    }

    /// Thread numbers and names.
    #[must_use]
    pub fn threads(&self) -> &[(u32, String)] {
        &self.threads
    }

    /// Events sorted by start time (ties by thread).
    #[must_use]
    pub fn events(&self) -> &[Event] {
        &self.events
    }

    /// Events that did not fit in a thread buffer and were discarded.
    #[must_use]
    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    /// Number of frame marks.
    #[must_use]
    pub fn frames(&self) -> usize {
        self.events
            .iter()
            .filter(|e| matches!(e.kind, EventKind::Frame))
            .count()
    }

    /// Per-name totals of the zones, longest total first (ties by name).
    #[must_use]
    pub fn zone_stats(&self) -> Vec<ZoneStat> {
        let mut stats: Vec<ZoneStat> = Vec::new();
        for event in &self.events {
            let EventKind::Zone { duration_ns } = event.kind else {
                continue;
            };
            match stats.iter_mut().find(|s| s.name == event.name) {
                Some(stat) => {
                    stat.count += 1;
                    stat.total_ns += duration_ns;
                    stat.max_ns = stat.max_ns.max(duration_ns);
                }
                None => stats.push(ZoneStat {
                    name: event.name,
                    count: 1,
                    total_ns: duration_ns,
                    max_ns: duration_ns,
                }),
            }
        }
        stats.sort_by(|a, b| b.total_ns.cmp(&a.total_ns).then(a.name.cmp(b.name)));
        stats
    }

    /// The zones nested per thread and aggregated by path: threads in order, each a depth-first
    /// walk with the siblings of the longest total first (ties by name).
    #[must_use]
    pub fn zone_tree(&self) -> Vec<ZoneNode> {
        let mut nodes: BTreeMap<(u32, String), ZoneNode> = BTreeMap::new();
        let mut stacks: BTreeMap<u32, Vec<String>> = BTreeMap::new();
        for event in &self.events {
            let EventKind::Zone { duration_ns } = event.kind else {
                continue;
            };
            let stack = stacks.entry(event.thread).or_default();
            stack.truncate(usize::from(event.depth));
            let path = match stack.last() {
                Some(parent) => format!("{parent}/{}", event.name),
                None => event.name.to_owned(),
            };
            stack.push(path.clone());
            let node = nodes
                .entry((event.thread, path.clone()))
                .or_insert_with(|| ZoneNode {
                    thread: event.thread,
                    depth: event.depth,
                    name: event.name,
                    path,
                    count: 0,
                    total_ns: 0,
                    self_ns: 0,
                });
            node.count += 1;
            node.total_ns += duration_ns;
        }
        let mut inside: BTreeMap<(u32, String), u64> = BTreeMap::new();
        for ((thread, path), node) in &nodes {
            if let Some((parent, _)) = path.rsplit_once('/') {
                *inside.entry((*thread, parent.to_owned())).or_default() += node.total_ns;
            }
        }
        for (key, node) in &mut nodes {
            node.self_ns = node
                .total_ns
                .saturating_sub(inside.get(key).copied().unwrap_or(0));
        }
        let mut children: BTreeMap<(u32, Option<String>), Vec<ZoneNode>> = BTreeMap::new();
        for ((thread, path), node) in nodes {
            let parent = path.rsplit_once('/').map(|(p, _)| p.to_owned());
            children.entry((thread, parent)).or_default().push(node);
        }
        for list in children.values_mut() {
            list.sort_by(|a, b| b.total_ns.cmp(&a.total_ns).then(a.name.cmp(b.name)));
        }
        let mut out = Vec::new();
        let roots: Vec<(u32, Option<String>)> = children
            .keys()
            .filter(|(_, parent)| parent.is_none())
            .cloned()
            .collect();
        for root in roots {
            walk(&mut children, &root, &mut out);
        }
        out
    }

    /// The zone tree as text, per frame over `frames` frames: a line per thread, then a line per
    /// zone indented two spaces per depth with its milliseconds per frame (total and self) and
    /// its calls per frame.
    #[must_use]
    pub fn breakdown(&self, frames: u64) -> String {
        let frames = frames.max(1) as f64;
        let mut out = String::new();
        let mut thread = None;
        for node in self.zone_tree() {
            if thread != Some(node.thread) {
                thread = Some(node.thread);
                let name = self
                    .threads
                    .iter()
                    .find(|(id, _)| *id == node.thread)
                    .map_or("", |(_, name)| name.as_str());
                let head = format!("thread {} {name}", node.thread);
                let _ = writeln!(
                    out,
                    "{head:<46}{:>12}{:>12}{:>12}",
                    "ms/frame", "self ms", "calls"
                );
            }
            let label = format!(
                "{:indent$}{}",
                "",
                node.name,
                indent = 2 + 2 * usize::from(node.depth)
            );
            let _ = writeln!(
                out,
                "{label:<46}{:>12.3}{:>12.3}{:>12.1}",
                node.total_ns as f64 / 1e6 / frames,
                node.self_ns as f64 / 1e6 / frames,
                node.count as f64 / frames,
            );
        }
        out
    }

    /// Renders the capture in the Chrome trace event format (open it in Perfetto or
    /// `chrome://tracing`): zones as complete events, counters as counter tracks, frame marks
    /// as global instants, and a name for every thread.
    #[must_use]
    pub fn to_chrome_json(&self) -> String {
        let mut out = String::from("{\"displayTimeUnit\":\"ms\",\"traceEvents\":[");
        let mut first = true;
        let mut separator = |out: &mut String| {
            if first {
                first = false;
            } else {
                out.push(',');
            }
        };
        for (thread, name) in &self.threads {
            separator(&mut out);
            let _ = write!(
                out,
                "{{\"name\":\"thread_name\",\"ph\":\"M\",\"pid\":1,\"tid\":{thread},\"args\":{{\"name\":"
            );
            push_json_string(&mut out, name);
            out.push_str("}}");
        }
        for event in &self.events {
            separator(&mut out);
            out.push_str("{\"name\":");
            push_json_string(&mut out, event.name);
            let micros = event.start_ns as f64 / 1000.0;
            match event.kind {
                EventKind::Zone { duration_ns } => {
                    let _ = write!(
                        out,
                        ",\"ph\":\"X\",\"ts\":{micros:.3},\"dur\":{:.3},\"pid\":1,\"tid\":{}}}",
                        duration_ns as f64 / 1000.0,
                        event.thread
                    );
                }
                EventKind::Counter { value } => {
                    let value = if value.is_finite() { value } else { 0.0 };
                    let _ = write!(
                        out,
                        ",\"ph\":\"C\",\"ts\":{micros:.3},\"pid\":1,\"tid\":{},\"args\":{{",
                        event.thread
                    );
                    push_json_string(&mut out, event.name);
                    let _ = write!(out, ":{value}}}}}");
                }
                EventKind::Frame => {
                    let _ = write!(
                        out,
                        ",\"ph\":\"i\",\"s\":\"g\",\"ts\":{micros:.3},\"pid\":1,\"tid\":{}}}",
                        event.thread
                    );
                }
            }
        }
        out.push_str("]}");
        out
    }
}

fn push_json_string(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if u32::from(c) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Moves the children of `key` into `out` depth-first, each followed by its own children.
fn walk(
    children: &mut BTreeMap<(u32, Option<String>), Vec<ZoneNode>>,
    key: &(u32, Option<String>),
    out: &mut Vec<ZoneNode>,
) {
    let Some(list) = children.remove(key) else {
        return;
    };
    for node in list {
        let below = (node.thread, Some(node.path.clone()));
        out.push(node);
        walk(children, &below, out);
    }
}
