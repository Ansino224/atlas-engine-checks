//! Prototype of the content-addressed task graph ([ADR 0030](../../../docs/adr/0030-engine-core-as-library-and-content-addressed-graph.md)):
//! derived cache keys, action keys over the hashes of dependency outputs, early cutoff, parallel
//! execution by level, purity check and a persistent cache. It measures what the design claims.
//!
//! ```text
//! cargo run -p example-build-graph --release                       # 100 000 nodes, 4 threads
//! cargo run -p example-build-graph --release -- --nodes 400000 --threads 8 --edits 50
//! ```
//! Options: `--nodes N` (half imports, half cooks), `--threads T`, `--edits K`.

mod graph;
pub mod key;
#[cfg(test)]
mod tests;

use std::process::ExitCode;
use std::time::Instant;

use atlas_core::{AtlasError, Result};

use crate::graph::{Builder, Graph, Inputs};

task_input! {
    /// An imported source file: which one and which edit of it.
    pub struct Source {
        /// Which source file.
        pub id: u32,
        /// Which edit of it.
        pub edit: u32,
    }
}

task_input! {
    /// A cooked asset: how its source is processed.
    pub struct Cook {
        /// Compression quality.
        pub quality: u8,
    }
}

task_input! {
    /// A pack of cooked assets.
    pub struct Pack {
        /// Which pack.
        pub index: u32,
    }
}

/// A synthetic project: `sources` imports, one cook per import, and packs of 100 cooks.
pub struct Project {
    /// The task graph.
    pub graph: Graph,
    /// Node of each import, in source order.
    pub imports: Vec<usize>,
}

/// Builds the synthetic project.
///
/// # Errors
/// If a node cannot be added.
pub fn project(sources: usize) -> Result<Project> {
    let mut graph = Graph::new();
    let mut imports = Vec::with_capacity(sources);
    let mut cooks = Vec::with_capacity(sources);
    for id in 0..sources {
        let id = u32::try_from(id)
            .map_err(|_| AtlasError::InvalidArgument("too many sources".into()))?;
        let import = graph.add(
            "import",
            1,
            &Source { id, edit: 0 },
            &[],
            |inputs: &Inputs<'_>| {
                // Stands for decoding a file: a deterministic function of its parameters.
                Ok(inputs.params.iter().rev().copied().collect())
            },
        )?;
        let cook = graph.add(
            "cook",
            1,
            &Cook { quality: 3 },
            &[import],
            |inputs: &Inputs<'_>| {
                // Stands for compressing it: a function of the imported bytes only.
                Ok(inputs.deps[0]
                    .iter()
                    .map(|b| b.wrapping_mul(3).wrapping_add(inputs.params[0]))
                    .collect())
            },
        )?;
        imports.push(import);
        cooks.push(cook);
    }
    for (index, group) in cooks.chunks(100).enumerate() {
        graph.add(
            "pack",
            1,
            &Pack {
                index: u32::try_from(index).unwrap_or(u32::MAX),
            },
            group,
            |inputs: &Inputs<'_>| {
                Ok(inputs
                    .deps
                    .iter()
                    .flat_map(|d| d.iter().take(4).copied())
                    .collect())
            },
        )?;
    }
    Ok(Project { graph, imports })
}

fn parse(flag: &str, value: Option<String>) -> Result<usize> {
    value
        .and_then(|text| text.parse().ok())
        .ok_or_else(|| AtlasError::InvalidArgument(format!("{flag} needs a number")))
}

fn run() -> Result<()> {
    let (mut nodes, mut threads, mut edits) = (100_000_usize, 4_usize, 10_usize);
    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--nodes" => nodes = parse(&flag, args.next())?,
            "--threads" => threads = parse(&flag, args.next())?,
            "--edits" => edits = parse(&flag, args.next())?,
            other => {
                return Err(AtlasError::InvalidArgument(format!(
                    "unknown option {other}"
                )))
            }
        }
    }
    let sources = nodes / 2;
    let mut project = project(sources)?;
    let total = project.graph.len();
    let mut builder = Builder::new(threads)?;
    println!(
        "{total} nodes ({sources} imports, {sources} cooks, {} packs), {threads} threads",
        total - 2 * sources
    );

    let folder = std::env::temp_dir().join(format!("atlas-build-graph-{}", std::process::id()));
    builder.journal(&folder)?;
    let started = Instant::now();
    let clean = builder.build(&project.graph)?;
    println!(
        "clean build            {:>9.1} ms, {} ran",
        started.elapsed().as_secs_f64() * 1e3,
        clean.executed().len()
    );

    let started = Instant::now();
    let nothing = builder.build(&project.graph)?;
    println!(
        "nothing changed        {:>9.1} ms, {} ran, {} keys reused, {} visited",
        started.elapsed().as_secs_f64() * 1e3,
        nothing.executed().len(),
        nothing.reused_keys,
        nothing.visited
    );

    for k in 0..edits {
        let id = u32::try_from(k * (sources / edits.max(1)).max(1)).unwrap_or(0);
        project
            .graph
            .set_params(project.imports[id as usize], &Source { id, edit: 1 })?;
    }
    let started = Instant::now();
    let edited = builder.build(&project.graph)?;
    println!(
        "{edits} sources edited      {:>9.1} ms, {} ran, {} visited, {} outputs changed",
        started.elapsed().as_secs_f64() * 1e3,
        edited.executed().len(),
        edited.visited,
        edited
            .outputs
            .iter()
            .zip(&clean.outputs)
            .filter(|(a, b)| a != b)
            .count()
    );

    let journal_bytes = std::fs::metadata(folder.join("journal.log")).map_or(0, |m| m.len());
    let started = Instant::now();
    builder.save(&folder)?;
    println!(
        "cache saved            {:>9.1} ms (the journal held {} KiB)",
        started.elapsed().as_secs_f64() * 1e3,
        journal_bytes / 1024
    );
    let mut restarted = Builder::new(threads)?;
    let started = Instant::now();
    restarted.load(&folder)?;
    println!(
        "cache loaded           {:>9.1} ms",
        started.elapsed().as_secs_f64() * 1e3
    );
    let started = Instant::now();
    let again = restarted.build(&project.graph)?;
    println!(
        "after a restart        {:>9.1} ms, {} ran",
        started.elapsed().as_secs_f64() * 1e3,
        again.executed().len()
    );
    let _ = std::fs::remove_dir_all(&folder);

    let started = Instant::now();
    let impure = builder.impure_nodes(&project.graph)?;
    println!(
        "purity check (2 runs)  {:>9.1} ms, {} impure",
        started.elapsed().as_secs_f64() * 1e3,
        impure.len()
    );
    builder.clear_cache();
    let started = Instant::now();
    let rebuilt = builder.build(&project.graph)?;
    println!(
        "cache cleared, rebuilt {:>9.1} ms, {} ran",
        started.elapsed().as_secs_f64() * 1e3,
        rebuilt.executed().len()
    );
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::from(2)
        }
    }
}
