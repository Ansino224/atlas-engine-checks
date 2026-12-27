//! The task graph and its incremental builder.
//!
//! A node is a pure function of its parameters and of the outputs of the nodes it depends on.
//! Its **action key** is the hash of everything it depends on: its name and version, its
//! parameters and the **hashes of the outputs** of its dependencies. If the key was seen before,
//! the output is taken from the cache and the task does not run; if it did not, the task runs and
//! its output is stored under its own hash. Because the keys use output hashes (not "this node
//! changed"), a dependency that was rebuilt but produced the same bytes does not trigger its
//! dependents: the *early cutoff* that makes incremental builds cheap.

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use atlas_core::{AtlasError, Result};
use atlas_history::Hash;
use atlas_jobs::JobSystem;

use crate::key::CacheKey;

/// What a task receives: its parameters and the outputs of its dependencies, in the order the
/// dependencies were declared.
pub struct Inputs<'a> {
    /// The serialised parameters (the bytes of its [`CacheKey`]).
    pub params: &'a [u8],
    /// The outputs of the dependencies.
    pub deps: &'a [Arc<Vec<u8>>],
}

type Run = Arc<dyn Fn(&Inputs<'_>) -> Result<Vec<u8>> + Send + Sync>;

struct Node {
    name: String,
    /// Hash of the name, so that the remembered parts of a node cannot match another node's.
    name_hash: Hash,
    version: u32,
    /// Hash of `params`, computed when they are set (once per edit, not once per build).
    params_hash: Hash,
    /// Hash of the tool (builder, importer binary) that runs the node; part of the key.
    tool: Hash,
    params: Vec<u8>,
    deps: Vec<usize>,
    run: Run,
}

static NEXT_GRAPH: AtomicU64 = AtomicU64::new(1);

/// A graph of tasks. Nodes can only depend on nodes added before them, so it is acyclic by
/// construction. Every change (a node added, parameters, tool or version replaced) is written to
/// an edit log, which is how a [`Builder`] knows what is dirty without looking at every node.
pub struct Graph {
    /// Identity of this graph, so a builder can tell it from another one.
    id: u64,
    /// Nodes that were added or edited, in order; its length is the graph's epoch.
    edits: Vec<usize>,
    /// For every node, the nodes that depend on it.
    dependents: Vec<Vec<usize>>,
    nodes: Vec<Node>,
    /// Nodes grouped by depth (see [`Graph::level_of`]); kept up to date by `add` because a node
    /// can only depend on earlier ones, so a level never changes after it is computed.
    levels: Vec<Vec<usize>>,
    /// Level of every node.
    level_numbers: Vec<usize>,
}

impl Default for Graph {
    fn default() -> Self {
        Self {
            id: NEXT_GRAPH.fetch_add(1, Ordering::Relaxed),
            edits: Vec::new(),
            dependents: Vec::new(),
            nodes: Vec::new(),
            levels: Vec::new(),
            level_numbers: Vec::new(),
        }
    }
}

impl Graph {
    /// Creates an empty graph.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a task and returns its number.
    ///
    /// # Errors
    /// `InvalidArgument` if a dependency is not an earlier node.
    pub fn add(
        &mut self,
        name: &str,
        version: u32,
        params: &impl CacheKey,
        deps: &[usize],
        run: impl Fn(&Inputs<'_>) -> Result<Vec<u8>> + Send + Sync + 'static,
    ) -> Result<usize> {
        let id = self.nodes.len();
        if let Some(bad) = deps.iter().find(|&&d| d >= id) {
            return Err(AtlasError::InvalidArgument(format!(
                "task `{name}` depends on {bad}, which is not an earlier node"
            )));
        }
        let level = deps
            .iter()
            .map(|&d| self.level_numbers[d] + 1)
            .max()
            .unwrap_or(0);
        if self.levels.len() <= level {
            self.levels.resize_with(level + 1, Vec::new);
        }
        self.levels[level].push(id);
        self.level_numbers.push(level);
        self.dependents.push(Vec::new());
        for &d in deps {
            self.dependents[d].push(id);
        }
        self.edits.push(id);
        let params = params.key_bytes();
        self.nodes.push(Node {
            name: name.to_owned(),
            name_hash: Hash::of(name.as_bytes()),
            version,
            params_hash: Hash::of(&params),
            tool: Hash::of(b""),
            params,
            deps: deps.to_vec(),
            run: Arc::new(run),
        });
        Ok(id)
    }

    /// Replaces the parameters of a node (an edit of its source, say).
    ///
    /// # Errors
    /// `InvalidArgument` if the node does not exist.
    pub fn set_params(&mut self, node: usize, params: &impl CacheKey) -> Result<()> {
        let slot = self
            .nodes
            .get_mut(node)
            .ok_or_else(|| AtlasError::InvalidArgument(format!("no node {node}")))?;
        slot.params = params.key_bytes();
        slot.params_hash = Hash::of(&slot.params);
        self.edits.push(node);
        Ok(())
    }

    /// Sets the hash of the tool that runs a node (the bytes of its importer, say). It is part
    /// of the action key, so changing the tool reruns the node even when its version number was
    /// not bumped by hand.
    ///
    /// # Errors
    /// `InvalidArgument` if the node does not exist.
    pub fn set_tool(&mut self, node: usize, tool: &[u8]) -> Result<()> {
        let slot = self
            .nodes
            .get_mut(node)
            .ok_or_else(|| AtlasError::InvalidArgument(format!("no node {node}")))?;
        slot.tool = Hash::of(tool);
        self.edits.push(node);
        Ok(())
    }

    /// Replaces the version of a node (its algorithm changed).
    ///
    /// # Errors
    /// `InvalidArgument` if the node does not exist.
    pub fn set_version(&mut self, node: usize, version: u32) -> Result<()> {
        let slot = self
            .nodes
            .get_mut(node)
            .ok_or_else(|| AtlasError::InvalidArgument(format!("no node {node}")))?;
        slot.version = version;
        self.edits.push(node);
        Ok(())
    }

    /// Number of nodes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Returns whether the graph has no nodes.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }
}

/// Why a node ran (or did not).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    /// The action was in the cache: nothing ran.
    Cached,
    /// First time this node was built (nothing to compare with).
    First,
    /// Its version changed.
    VersionChanged,
    /// Its tool hash changed (see [`Graph::set_tool`]).
    ToolChanged,
    /// Its parameters changed.
    ParamsChanged,
    /// The output of the dependency in this position (in declaration order) changed.
    DependencyChanged(usize),
    /// None of the parts differs from the last build, but the action was not in the cache (the
    /// cache was cleared).
    CacheMiss,
}

/// What a build did.
#[derive(Debug)]
pub struct Report {
    /// The output hash of every node.
    pub outputs: Vec<Hash>,
    /// The reason of every node.
    pub reasons: Vec<Reason>,
    /// How many nodes reused the key of the last build without hashing it again (first level of
    /// the check: version, tool, parameters and dependency outputs all equal to last time).
    pub reused_keys: usize,
    /// How many nodes the build looked at: the dirty ones and the ones whose dependencies
    /// changed. The others kept their output from the last build without any work.
    pub visited: usize,
}

impl Report {
    /// Nodes that actually ran.
    #[must_use]
    pub fn executed(&self) -> Vec<usize> {
        self.reasons
            .iter()
            .enumerate()
            .filter(|(_, r)| **r != Reason::Cached)
            .map(|(i, _)| i)
            .collect()
    }
}

/// The parts of a node's key at its last build, kept to explain the next one.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Parts {
    name: Hash,
    version: u32,
    tool: Hash,
    params: Hash,
    deps: Vec<Hash>,
}

/// The result of the last successful build, for the dirty walk: which graph, at which epoch,
/// with which outputs.
struct Last {
    graph: u64,
    epoch: usize,
    outputs: Vec<Hash>,
}

/// What the builder remembers of a node from its last successful build.
#[derive(Clone)]
struct Memory {
    parts: Parts,
    key: Hash,
}

/// The incremental builder: the blob store, the action cache and the memory of the last build.
pub struct Builder {
    blobs: HashMap<Hash, Arc<Vec<u8>>>,
    actions: HashMap<Hash, Hash>,
    previous: Vec<Option<Memory>>,
    last: Option<Last>,
    jobs: JobSystem,
    journal: Option<Journal>,
}

/// The write-ahead journal: an append-only file of the results of a build, so that a build that
/// is never saved is not lost. See [`Builder::journal`].
struct Journal {
    folder: PathBuf,
    file: File,
}

/// Work of one node inside a level.
struct Slot {
    node: usize,
    parts: Parts,
    key: Hash,
    reused: bool,
    output: Option<Hash>,
    fresh: Option<Result<Vec<u8>>>,
}

impl Slot {
    fn new(node: usize) -> Self {
        Self {
            node,
            parts: Parts {
                name: Hash::of(b""),
                version: 0,
                tool: Hash::of(b""),
                params: Hash::of(b""),
                deps: Vec::new(),
            },
            key: Hash::of(b""),
            reused: false,
            output: None,
            fresh: None,
        }
    }
}

impl Builder {
    /// Creates a builder that runs tasks on `threads` threads.
    ///
    /// # Errors
    /// If the threads cannot be created.
    pub fn new(threads: usize) -> Result<Self> {
        Ok(Self {
            blobs: HashMap::new(),
            actions: HashMap::new(),
            previous: Vec::new(),
            last: None,
            jobs: JobSystem::new(threads)?,
            journal: None,
        })
    }

    /// Forgets every cached action and output (the memory of the last build stays, to explain
    /// why things ran).
    pub fn clear_cache(&mut self) {
        self.blobs.clear();
        self.actions.clear();
        self.last = None;
    }

    fn action_key(graph: &Graph, node: usize, parts: &Parts) -> Hash {
        let n = &graph.nodes[node];
        let mut bytes =
            Vec::with_capacity(64 + n.name.len() + n.params.len() + 32 * parts.deps.len());
        bytes.extend_from_slice(&(n.name.len() as u64).to_le_bytes());
        bytes.extend_from_slice(n.name.as_bytes());
        bytes.extend_from_slice(&n.version.to_le_bytes());
        bytes.extend_from_slice(parts.tool.as_bytes());
        bytes.extend_from_slice(parts.params.as_bytes());
        for dep in &parts.deps {
            bytes.extend_from_slice(dep.as_bytes());
        }
        Hash::of(&bytes)
    }

    /// The parts and the action key of every node of a level (parallel: it is only hashing).
    /// First level of the check: if the parts are what they were at the last build, the key is
    /// too, and it is taken from memory without hashing.
    fn compute_keys(&self, graph: &Graph, outputs: &[Hash], slots: &mut [Slot]) {
        let previous = &self.previous;
        self.jobs.parallel_for_each_mut(slots, |slot| {
            let node = &graph.nodes[slot.node];
            slot.parts = Parts {
                name: node.name_hash,
                version: node.version,
                tool: node.tool,
                params: node.params_hash,
                deps: node.deps.iter().map(|&d| outputs[d]).collect(),
            };
            match previous[slot.node].as_ref() {
                Some(memory) if memory.parts == slot.parts => {
                    slot.key = memory.key;
                    slot.reused = true;
                }
                _ => slot.key = Self::action_key(graph, slot.node, &slot.parts),
            }
        });
    }

    /// Builds the graph: runs what the cache cannot answer and returns every node's output.
    ///
    /// Only dirty nodes are looked at: those added or edited since the last build of this graph
    /// by this builder (from the graph's edit log), and the dependents of any node whose output
    /// changed. Every other node keeps its output from last time without any work, so a build
    /// with nothing edited costs one copy of the output list.
    ///
    /// # Errors
    /// The first error of a task (by node number); everything that did not depend on it is
    /// still built and cached. After an error the next build looks at every node again.
    pub fn build(&mut self, graph: &Graph) -> Result<Report> {
        let n = graph.nodes.len();
        let (mut outputs, mut active) = self.starting_point(graph);
        let mut reasons = vec![Reason::Cached; n];
        self.previous.resize(n, None);
        let mut first_error: Option<(usize, AtlasError)> = None;
        let mut failed = vec![false; n];
        let (mut reused_keys, mut visited) = (0, 0);
        let mut journaled: Vec<(Hash, Hash)> = Vec::new();
        for level in &graph.levels {
            let mut slots: Vec<Slot> = level
                .iter()
                .filter(|&&node| active[node])
                .map(|&node| Slot::new(node))
                .collect();
            if slots.is_empty() {
                continue;
            }
            visited += slots.len();
            // 1. The action key of every node of the level.
            self.compute_keys(graph, &outputs, &mut slots);
            // 2. Ask the cache (sequential: cheap lookups).
            for slot in &mut slots {
                if graph.nodes[slot.node].deps.iter().any(|&d| failed[d]) {
                    failed[slot.node] = true;
                    continue;
                }
                if let Some(out) = self.actions.get(&slot.key) {
                    if self.blobs.contains_key(out) {
                        slot.output = Some(*out);
                    }
                }
            }
            // 3. Run what is missing (parallel).
            self.run_missing(graph, &outputs, &failed, &mut slots);
            // 4. Record the results (sequential, in node order: deterministic).
            for slot in slots {
                let id = slot.node;
                if failed[id] {
                    continue;
                }
                reused_keys += usize::from(slot.reused);
                if let Some(output) = slot.output {
                    reasons[id] = Reason::Cached;
                    Self::settle(graph, id, output, &mut outputs, &mut active);
                } else if let Some(result) = slot.fresh {
                    match result {
                        Ok(bytes) => {
                            let hash = Hash::of(&bytes);
                            self.blobs.entry(hash).or_insert_with(|| Arc::new(bytes));
                            self.actions.insert(slot.key, hash);
                            journaled.push((slot.key, hash));
                            reasons[id] = Self::explain(
                                self.previous[id].as_ref().map(|m| &m.parts),
                                &slot.parts,
                            );
                            Self::settle(graph, id, hash, &mut outputs, &mut active);
                        }
                        Err(error) => {
                            failed[id] = true;
                            if first_error.as_ref().is_none_or(|(at, _)| id < *at) {
                                first_error = Some((id, error));
                            }
                            continue;
                        }
                    }
                }
                self.previous[id] = Some(Memory {
                    parts: slot.parts,
                    key: slot.key,
                });
            }
        }
        // Commit last: the results are appended to the journal once, after the whole build, and
        // made durable with one `fsync`. A record is only trusted when its checksum matches.
        self.append_to_journal(&journaled)?;
        if let Some((_, error)) = first_error {
            self.last = None;
            return Err(error);
        }
        self.last = Some(Last {
            graph: graph.id,
            epoch: graph.edits.len(),
            outputs: outputs.clone(),
        });
        Ok(Report {
            outputs,
            reasons,
            reused_keys: reused_keys + (n - visited),
            visited,
        })
    }

    /// The outputs to start from and which nodes are dirty: after a build of this same graph,
    /// the last outputs and the nodes edited since; otherwise nothing is known and every node
    /// is dirty.
    fn starting_point(&self, graph: &Graph) -> (Vec<Hash>, Vec<bool>) {
        let n = graph.nodes.len();
        let mut outputs = vec![Hash::of(b""); n];
        match &self.last {
            Some(last) if last.graph == graph.id && last.epoch <= graph.edits.len() => {
                outputs[..last.outputs.len()].copy_from_slice(&last.outputs);
                let mut active = vec![false; n];
                for &node in &graph.edits[last.epoch..] {
                    active[node] = true;
                }
                (outputs, active)
            }
            _ => (outputs, vec![true; n]),
        }
    }

    /// Stores the output of a node; if it differs from the last one, its dependents are dirty.
    fn settle(graph: &Graph, id: usize, output: Hash, outputs: &mut [Hash], active: &mut [bool]) {
        if outputs[id] != output {
            for &dependent in &graph.dependents[id] {
                active[dependent] = true;
            }
        }
        outputs[id] = output;
    }

    /// Runs the tasks of a level that the cache could not answer (parallel).
    fn run_missing(&self, graph: &Graph, outputs: &[Hash], failed: &[bool], slots: &mut [Slot]) {
        let blobs = &self.blobs;
        self.jobs.parallel_for_each_mut(slots, |slot| {
            if slot.output.is_some() || failed[slot.node] {
                return;
            }
            let node = &graph.nodes[slot.node];
            let deps: Vec<Arc<Vec<u8>>> = node
                .deps
                .iter()
                .filter_map(|&d| blobs.get(&outputs[d]).cloned())
                .collect();
            slot.fresh = Some((node.run)(&Inputs {
                params: &node.params,
                deps: &deps,
            }));
        });
    }

    fn explain(previous: Option<&Parts>, now: &Parts) -> Reason {
        let Some(before) = previous else {
            return Reason::First;
        };
        if before.version != now.version {
            Reason::VersionChanged
        } else if before.tool != now.tool {
            Reason::ToolChanged
        } else if before.params != now.params {
            Reason::ParamsChanged
        } else if let Some(position) = before.deps.iter().zip(&now.deps).position(|(a, b)| a != b) {
            Reason::DependencyChanged(position)
        } else {
            Reason::CacheMiss
        }
    }

    /// Runs every node twice with the same inputs and returns the nodes whose two outputs
    /// differ: impure tasks (they read a clock, a global, the environment). A task that is not
    /// reproducible makes every cache that stores its output wrong, so it has to be found.
    ///
    /// # Errors
    /// The first error of a task.
    pub fn impure_nodes(&mut self, graph: &Graph) -> Result<Vec<usize>> {
        let report = self.build(graph)?;
        let mut impure = Vec::new();
        for (id, node) in graph.nodes.iter().enumerate() {
            let deps: Vec<Arc<Vec<u8>>> = node
                .deps
                .iter()
                .filter_map(|&d| self.blobs.get(&report.outputs[d]).cloned())
                .collect();
            let inputs = Inputs {
                params: &node.params,
                deps: &deps,
            };
            let (a, b) = ((node.run)(&inputs)?, (node.run)(&inputs)?);
            if Hash::of(&a) != Hash::of(&b) || Hash::of(&a) != report.outputs[id] {
                impure.push(id);
            }
        }
        Ok(impure)
    }

    /// Starts journaling into `folder`: after every build the new results are appended to
    /// `journal.log` (one record per executed node: action key, output hash, output bytes, and a
    /// checksum of all of it) with a single `fsync`, so a build that is never saved survives a
    /// crash. [`Builder::load`] replays the journal; [`Builder::save`] is a checkpoint that
    /// writes the full pack and empties the journal. A record cut short or damaged ends the
    /// replay: what comes before it is kept, the rest is simply rebuilt.
    ///
    /// # Errors
    /// I/O errors, as coded errors.
    pub fn journal(&mut self, folder: &Path) -> Result<()> {
        std::fs::create_dir_all(folder)?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(folder.join(JOURNAL))?;
        self.journal = Some(Journal {
            folder: folder.to_path_buf(),
            file,
        });
        Ok(())
    }

    fn append_to_journal(&mut self, results: &[(Hash, Hash)]) -> Result<()> {
        let Some(journal) = self.journal.as_mut() else {
            return Ok(());
        };
        if results.is_empty() {
            return Ok(());
        }
        let mut buffer = Vec::new();
        for (key, output) in results {
            let Some(bytes) = self.blobs.get(output) else {
                continue;
            };
            // Header (payload length and checksum) is written last, over the payload in place.
            let start = buffer.len();
            buffer.resize(start + 40, 0);
            buffer.extend_from_slice(key.as_bytes());
            buffer.extend_from_slice(output.as_bytes());
            buffer.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
            buffer.extend_from_slice(bytes);
            let payload = &buffer[start + 40..];
            let (length, sum) = (payload.len() as u64, Hash::of(payload));
            buffer[start..start + 8].copy_from_slice(&length.to_le_bytes());
            buffer[start + 8..start + 40].copy_from_slice(sum.as_bytes());
        }
        journal.file.seek(SeekFrom::End(0))?;
        journal.file.write_all(&buffer)?;
        journal.file.sync_all()?;
        Ok(())
    }

    /// Saves the cache into a folder: one pack file with every output (hash, length, bytes) and
    /// the action table as text. A cache does not need the durability of a database, because
    /// everything in it can be recomputed and is verified on reading, so each file is written
    /// once with a single `fsync` and put in place by a rename.
    ///
    /// # Errors
    /// I/O errors, as coded errors.
    pub fn save(&self, folder: &Path) -> Result<()> {
        std::fs::create_dir_all(folder)?;
        let mut blobs: Vec<(&Hash, &Arc<Vec<u8>>)> = self.blobs.iter().collect();
        blobs.sort_by_key(|(hash, _)| **hash);
        write_atomically(&folder.join("blobs.pack"), |out| {
            for (hash, bytes) in blobs {
                out.write_all(hash.as_bytes())?;
                out.write_all(&(bytes.len() as u64).to_le_bytes())?;
                out.write_all(bytes)?;
            }
            Ok(())
        })?;
        let mut lines: Vec<String> = self
            .actions
            .iter()
            .map(|(key, output)| format!("{key} {output}"))
            .collect();
        lines.sort();
        write_atomically(&folder.join("actions.txt"), |out| {
            out.write_all(lines.join("\n").as_bytes())
        })?;
        if let Some(journal) = self.journal.as_ref() {
            if journal.folder == folder {
                // Everything the journal held is now in the pack.
                journal.file.set_len(0)?;
                journal.file.sync_all()?;
            }
        }
        Ok(())
    }

    /// Loads a cache saved by [`Builder::save`]; every output is checked against its hash on
    /// reading, so a damaged file is refused instead of poisoning a build.
    ///
    /// # Errors
    /// I/O errors, a truncated or damaged pack, a missing output, or a malformed action table.
    pub fn load(&mut self, folder: &Path) -> Result<()> {
        let pack = read_or_empty(&folder.join("blobs.pack"))?;
        let mut loaded: HashMap<Hash, Arc<Vec<u8>>> = HashMap::new();
        let mut at = 0_usize;
        while at < pack.len() {
            let header = pack
                .get(at..at + 40)
                .ok_or_else(|| AtlasError::InvalidArgument("truncated pack header".into()))?;
            let mut raw = [0_u8; 32];
            raw.copy_from_slice(&header[..32]);
            let mut size = [0_u8; 8];
            size.copy_from_slice(&header[32..]);
            let size = usize::try_from(u64::from_le_bytes(size))
                .map_err(|_| AtlasError::InvalidArgument("absurd object size".into()))?;
            let start = at + 40;
            let bytes = start
                .checked_add(size)
                .and_then(|end| pack.get(start..end))
                .ok_or_else(|| AtlasError::InvalidArgument("truncated pack object".into()))?;
            let hash = Hash::from_bytes(raw);
            if Hash::of(bytes) != hash {
                return Err(AtlasError::InvalidArgument(format!(
                    "object {hash} does not match its hash"
                )));
            }
            loaded.insert(hash, Arc::new(bytes.to_vec()));
            at = start + size;
        }
        let text = String::from_utf8(read_or_empty(&folder.join("actions.txt"))?)
            .map_err(|_| AtlasError::InvalidArgument("the action table is not text".into()))?;
        let mut actions = HashMap::new();
        for line in text.lines() {
            let mut parts = line.split(' ');
            let (Some(key), Some(output), None) = (parts.next(), parts.next(), parts.next()) else {
                return Err(AtlasError::InvalidArgument(format!(
                    "bad action line `{line}`"
                )));
            };
            let (Some(key), Some(output)) = (Hash::from_hex(key), Hash::from_hex(output)) else {
                return Err(AtlasError::InvalidArgument(format!("bad hash in `{line}`")));
            };
            if !loaded.contains_key(&output) {
                return Err(AtlasError::InvalidArgument(format!(
                    "action {key} points at the missing object {output}"
                )));
            }
            actions.insert(key, output);
        }
        replay_journal(
            &read_or_empty(&folder.join(JOURNAL))?,
            &mut loaded,
            &mut actions,
        );
        self.blobs.extend(loaded);
        self.actions.extend(actions);
        Ok(())
    }
}

const JOURNAL: &str = "journal.log";

/// The bytes of a file, or none if it does not exist (a cache that was never saved has no pack).
fn read_or_empty(path: &Path) -> Result<Vec<u8>> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(bytes),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error.into()),
    }
}

/// Applies the records of a journal until the first one that is cut short or fails its checks.
fn replay_journal(
    log: &[u8],
    blobs: &mut HashMap<Hash, Arc<Vec<u8>>>,
    actions: &mut HashMap<Hash, Hash>,
) {
    let mut at = 0_usize;
    while let Some(header) = log.get(at..at + 40) {
        let mut size = [0_u8; 8];
        size.copy_from_slice(&header[..8]);
        let Ok(size) = usize::try_from(u64::from_le_bytes(size)) else {
            return;
        };
        let start = at + 40;
        let Some(payload) = start.checked_add(size).and_then(|end| log.get(start..end)) else {
            return;
        };
        let mut sum = [0_u8; 32];
        sum.copy_from_slice(&header[8..]);
        if Hash::of(payload) != Hash::from_bytes(sum) || payload.len() < 72 {
            return;
        }
        let (mut key, mut output, mut length) = ([0_u8; 32], [0_u8; 32], [0_u8; 8]);
        key.copy_from_slice(&payload[..32]);
        output.copy_from_slice(&payload[32..64]);
        length.copy_from_slice(&payload[64..72]);
        let bytes = &payload[72..];
        let (key, output) = (Hash::from_bytes(key), Hash::from_bytes(output));
        if u64::from_le_bytes(length) != bytes.len() as u64 || Hash::of(bytes) != output {
            return;
        }
        blobs.insert(output, Arc::new(bytes.to_vec()));
        actions.insert(key, output);
        at = start + size;
    }
}

/// Writes a file through a temporary one: one `fsync`, then a rename, so a cut leaves the old
/// file or the new one, never half of it.
fn write_atomically(
    path: &Path,
    write: impl FnOnce(&mut BufWriter<File>) -> std::io::Result<()>,
) -> Result<()> {
    let temp = path.with_extension("tmp");
    let mut out = BufWriter::new(File::create(&temp)?);
    write(&mut out)?;
    out.flush()?;
    out.get_ref().sync_all()?;
    drop(out);
    std::fs::rename(&temp, path)?;
    Ok(())
}
