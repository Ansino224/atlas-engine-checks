//! Memory per entity of the generated scene: where the bytes go, stage by stage, for 10 000,
//! 100 000 and 300 000 entities.
//!
//! ```text
//! cargo bench -p atlas-scene --bench memory
//! ```
//!
//! The parent process starts one child per size and run. The child loads the scene in stages
//! and, at each one, prints `STAGE <name>` and waits for a line on its standard input; the
//! parent reads the child's working set from the operating system (Windows `tasklist`, the
//! child's process id) while the child waits, then lets it continue. At the end the child
//! prints its structural accounting (`ACCOUNT <key> <bytes>`): the report of the World
//! (`World::memory_report`), the layers of the World, and estimates of the loader structures
//! (flat table, cache, prefab library) from the real types and lengths. No `unsafe` code.
//! Not gated by `atlas-ci bench`.

#[path = "load/accounting.rs"]
mod accounting;
#[path = "load/scene.rs"]
#[expect(
    dead_code,
    reason = "the load benchmark and the tests use the rest of the shared generator"
)]
mod scene;

use std::io::{BufRead, BufReader, Write};
use std::mem::size_of;
use std::process::{Child, Command, ExitCode, Stdio};

use atlas_core::{AtlasError, Result};
use atlas_ecs::World;
use atlas_format::StableId;
use atlas_reflect::Value;
use atlas_scene::{
    propagate, spawn_flat_registered, Flat, FlatEntity, FlatRelation, FlattenCache, FlattenLimits,
    Instance, Override, PathMark, Prefab, PrefabLibrary, Relation,
};

/// Houses per size: 10 000, 100 000 and 300 000 entities (8 per house).
const HOUSES: [usize; 3] = [1_250, 12_500, 37_500]; // fixed: the three sizes of the question
/// Houses of the largest size, which is run only when this much memory is free.
const LARGEST_HOUSES: usize = 37_500; // fixed: the largest size of the question
/// Free physical memory, in gigabytes, below which the largest size is not run (owner's floor).
const MIN_FREE_GB: f64 = 8.0; // fixed: the owner's floor for the largest size
/// Runs per size; each run is one child process.
const RUNS: usize = 3; // fixed: runs per size, medians reported
/// Flag of the child process that runs one size.
const CHILD_FLAG: &str = "--child"; // fixed: the child-process protocol of this file
/// Name of the prefab of the house, in the library.
const HOUSE_PREFAB: &str = "house"; // fixed: the name the scene generator uses

/// The accounting lines of a child, in the order it printed them.
type Accounts = Vec<(String, u64)>;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    if let Some(at) = args.iter().position(|a| a == CHILD_FLAG) {
        let houses = args.get(at + 1).and_then(|v| v.parse::<usize>().ok());
        let Some(houses) = houses else {
            eprintln!("{CHILD_FLAG} needs a number of houses");
            return ExitCode::from(2);
        };
        return match run_child(houses) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("memory benchmark child failed: {error}");
                ExitCode::from(2)
            }
        };
    }
    match parent() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("memory benchmark failed: {error}");
            ExitCode::from(2)
        }
    }
}

fn io_error(error: &std::io::Error) -> AtlasError {
    AtlasError::Internal(format!("the benchmark pipe failed: {error}"))
}

/// Writes `STAGE <name>`, then waits until the parent has read the working set and answers.
fn stage(name: &str) -> Result<()> {
    let mut out = std::io::stdout().lock();
    writeln!(out, "STAGE {name}").map_err(|e| io_error(&e))?;
    out.flush().map_err(|e| io_error(&e))?;
    drop(out);
    let mut answer = String::new();
    let read = std::io::stdin()
        .lock()
        .read_line(&mut answer)
        .map_err(|e| io_error(&e))?;
    if read == 0 {
        return Err(AtlasError::Internal("the parent closed the pipe".into()));
    }
    Ok(())
}

fn put(accounts: &mut Accounts, key: impl Into<String>, value: usize) {
    accounts.push((key.into(), value as u64));
}

/// The child: loads the scene of `houses` houses, stage by stage, and prints its accounting.
fn run_child(houses: usize) -> Result<()> {
    let mut accounts = Accounts::new();
    let text = scene::scene_text(houses);
    stage("baseline (input text held)")?;

    let library = scene::house_library()?;
    let scene_doc = Prefab::from_text(scene::SCENE_FILE, &text)?;
    stage("after parse")?;

    let registry = scene::registry()?;
    let mut cache = FlattenCache::new();
    let flat = cache.flatten(&scene_doc, &library, &FlattenLimits::default())?;
    record_flat(&mut accounts, flat, &scene_doc, &library);
    stage("after flatten with cache")?;

    let mut world = World::new();
    spawn_flat_registered(&mut world, flat, &registry)?;
    stage("after spawn_flat_registered")?;

    propagate(&mut world)?;
    record_world(&mut accounts, &world);
    stage("after propagate (WorldMatrix added)")?;

    drop(cache);
    stage("after dropping the cache and the flat table")?;

    drop(library);
    drop(scene_doc);
    stage("World only (library and parsed scene dropped)")?;

    drop(world);
    stage("after dropping the input text")?;

    let mut out = std::io::stdout().lock();
    for (key, value) in &accounts {
        writeln!(out, "ACCOUNT {key} {value}").map_err(|e| io_error(&e))?;
    }
    writeln!(out, "END").map_err(|e| io_error(&e))?;
    out.flush().map_err(|e| io_error(&e))?;
    Ok(())
}

/// The accounting of the loader structures, estimated from the real types and lengths.
fn record_flat(accounts: &mut Accounts, flat: &Flat, scene_doc: &Prefab, library: &PrefabLibrary) {
    put(accounts, "flat entities", flat.entities.len());
    put(accounts, "flat relations", flat.relations.len());
    let flat_table = flat_bytes(flat);
    let scene_bytes = prefab_bytes(scene_doc);
    let library_table = library_bytes(library);
    put(accounts, "flat table bytes", flat_table);
    put(accounts, "scene document bytes", scene_bytes);
    put(accounts, "prefab library bytes", library_table);
    // The cache keeps a copy of the scene and of the library next to the flat table.
    put(accounts, "cache copies bytes", scene_bytes + library_table);
}

/// The layers and the report of the World.
fn record_world(accounts: &mut Accounts, world: &World) {
    let report = world.memory_report();
    let layers = accounting::world_layers(world);
    put(accounts, "entities", report.entities);
    put(accounts, "archetypes", report.archetypes);
    put(accounts, "chunks", report.chunks);
    put(accounts, "empty chunks", report.empty_chunks);
    put(accounts, "row slots", report.row_slots);
    put(accounts, "column bytes in use", report.column_bytes_in_use);
    put(
        accounts,
        "column bytes allocated",
        report.column_bytes_allocated,
    );
    put(
        accounts,
        "entity list bytes in use",
        report.entity_list_bytes_in_use,
    );
    put(
        accounts,
        "entity list bytes allocated",
        report.entity_list_bytes_allocated,
    );
    put(accounts, "change mark bytes", report.change_mark_bytes);
    put(
        accounts,
        "chunk structure bytes",
        report.chunk_structure_bytes,
    );
    put(
        accounts,
        "archetype structure bytes",
        report.archetype_structure_bytes,
    );
    put(accounts, "index slots", report.index_slots);
    put(accounts, "index bytes", report.index_bytes);
    put(
        accounts,
        "archetype index bytes",
        report.archetype_index_bytes,
    );
    put(accounts, "empty chunk bytes", report.empty_chunk_bytes);
    put(accounts, "report total bytes", report.total_bytes());
    for column in &report.columns {
        let name = column
            .type_name
            .rsplit("::")
            .next()
            .unwrap_or(column.type_name);
        put(
            accounts,
            format!("column {name} element"),
            column.element_size,
        );
        put(accounts, format!("column {name} rows"), column.rows);
        put(accounts, format!("column {name} capacity"), column.capacity);
    }
    put(accounts, "label heap bytes", layers.label_heap);
    put(accounts, "unused capacity bytes", layers.unused_capacity);
    put(accounts, "layers total bytes", layers.total());
    put(
        accounts,
        "empty chunk capacity bytes",
        layers.empty_chunk_capacity,
    );
}

/// Heap bytes of a value beyond its inline size (which its container counts).
fn value_heap(value: &Value) -> usize {
    match value {
        Value::Str(text) => text.capacity(),
        Value::List(items) => {
            items.capacity() * size_of::<Value>() + items.iter().map(value_heap).sum::<usize>()
        }
        Value::Struct(fields) => fields_bytes(fields),
        _ => 0,
    }
}

fn fields_bytes(fields: &Vec<(String, Value)>) -> usize {
    fields.capacity() * size_of::<(String, Value)>()
        + fields
            .iter()
            .map(|(name, value)| name.capacity() + value_heap(value))
            .sum::<usize>()
}

fn ids_bytes(ids: &Vec<StableId>) -> usize {
    ids.capacity() * size_of::<StableId>() + ids.iter().map(|id| id.as_str().len()).sum::<usize>()
}

fn strings_bytes(texts: &Vec<String>) -> usize {
    texts.capacity() * size_of::<String>() + texts.iter().map(String::capacity).sum::<usize>()
}

fn relation_bytes(relations: &Vec<FlatRelation>) -> usize {
    relations.capacity() * size_of::<FlatRelation>()
        + relations
            .iter()
            .map(|r| r.from.as_str().len() + r.kind.len() + r.to.as_str().len())
            .sum::<usize>()
}

/// Bytes of the flat table: the entities with their identifiers, origins and fields, and the
/// two relation lists.
fn flat_bytes(flat: &Flat) -> usize {
    let entities: usize = flat
        .entities
        .iter()
        .map(|e: &FlatEntity| e.id.as_str().len() + ids_bytes(&e.origin) + fields_bytes(&e.fields))
        .sum();
    entities
        + flat.entities.capacity() * size_of::<FlatEntity>()
        + relation_bytes(&flat.relations)
        + relation_bytes(&flat.dropped_relations)
}

/// Bytes of a prefab document: its marks, relations, entities and instances, with their
/// overrides. The inline size of each list element is counted by its list.
fn prefab_bytes(prefab: &Prefab) -> usize {
    let marks: usize = prefab
        .marks
        .iter()
        .map(|m: &PathMark| ids_bytes(&m.entity) + strings_bytes(&m.path))
        .sum();
    let relations: usize = prefab
        .relations
        .iter()
        .map(|r: &Relation| r.kind.capacity() + ids_bytes(&r.from) + ids_bytes(&r.to))
        .sum();
    let entities: usize = prefab
        .entities
        .iter()
        .map(|e| e.id.as_str().len() + fields_bytes(&e.fields))
        .sum();
    let instances: usize = prefab.instances.iter().map(instance_bytes).sum();
    size_of::<Prefab>()
        + marks
        + prefab.marks.capacity() * size_of::<PathMark>()
        + relations
        + prefab.relations.capacity() * size_of::<Relation>()
        + entities
        + prefab.entities.capacity() * size_of::<atlas_scene::Entity>()
        + instances
        + prefab.instances.capacity() * size_of::<Instance>()
}

fn instance_bytes(instance: &Instance) -> usize {
    let overrides: usize = instance
        .overrides
        .iter()
        .map(|o: &Override| {
            ids_bytes(&o.target)
                + strings_bytes(&o.path)
                + match &o.op {
                    atlas_scene::OverrideOp::Set(value)
                    | atlas_scene::OverrideOp::Replace(value) => value_heap(value),
                    atlas_scene::OverrideOp::Unset | atlas_scene::OverrideOp::Remove => 0,
                }
        })
        .sum();
    instance.id.as_str().len()
        + instance.prefab.capacity()
        + overrides
        + instance.overrides.capacity() * size_of::<Override>()
}

/// Bytes of the library: the house prefab, its name and the library itself (the table of the
/// library is counted by size, its nodes are not).
fn library_bytes(library: &PrefabLibrary) -> usize {
    size_of::<PrefabLibrary>()
        + library.get(HOUSE_PREFAB).map_or(0, |p| {
            prefab_bytes(p) + HOUSE_PREFAB.len() + size_of::<String>()
        })
}

/// The parent: runs every size, samples each child at each stage, and prints the two tables.
fn parent() -> Result<()> {
    let program = std::env::current_exe().map_err(|e| io_error(&e))?;
    let free = free_memory_gb();
    println!(
        "threads: {}; free physical memory: {free:.1} GB; runs per size: {RUNS}",
        std::thread::available_parallelism().map_or(0, usize::from)
    );
    let largest_allowed = free >= MIN_FREE_GB;
    if !largest_allowed {
        println!(
            "free memory is below {MIN_FREE_GB} GB: the {LARGEST_HOUSES}-house size is not run"
        );
    }
    for houses in HOUSES {
        if houses == LARGEST_HOUSES && !largest_allowed {
            continue;
        }
        let entities = houses * scene::ENTITIES_PER_HOUSE;
        let mut stage_runs: Vec<Vec<(String, f64)>> = Vec::new();
        let mut first: Option<Accounts> = None;
        for _ in 0..RUNS {
            let (stages, accounts) = run_once(&program, houses)?;
            stage_runs.push(stages);
            match &first {
                None => first = Some(accounts),
                Some(prev) if *prev != accounts => {
                    return Err(AtlasError::Internal(
                        "two runs of one size gave different accounting".into(),
                    ));
                }
                Some(_) => {}
            }
        }
        let accounts = first.ok_or_else(|| AtlasError::Internal("no run".into()))?;
        print_stages(entities, &stage_runs);
        print_per_entity(entities, &accounts, &stage_runs);
    }
    Ok(())
}

/// One child process: its stages (name and working set in megabytes) and its accounting.
fn run_once(program: &std::path::Path, houses: usize) -> Result<(Vec<(String, f64)>, Accounts)> {
    let mut child: Child = Command::new(program)
        .arg(CHILD_FLAG)
        .arg(houses.to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| io_error(&e))?;
    let pid = child.id();
    let mut input = child
        .stdin
        .take()
        .ok_or_else(|| AtlasError::Internal("no pipe to the child".into()))?;
    let output = child
        .stdout
        .take()
        .ok_or_else(|| AtlasError::Internal("no output of the child".into()))?;
    let mut stages = Vec::new();
    let mut accounts = Accounts::new();
    let mut finished = false;
    for line in BufReader::new(output).lines() {
        let line = line.map_err(|e| io_error(&e))?;
        if let Some(name) = line.strip_prefix("STAGE ") {
            let mb = working_set_mb(pid).unwrap_or(f64::NAN);
            stages.push((name.to_owned(), mb));
            writeln!(input).map_err(|e| io_error(&e))?;
            input.flush().map_err(|e| io_error(&e))?;
        } else if let Some(rest) = line.strip_prefix("ACCOUNT ") {
            if let Some((key, value)) = rest.rsplit_once(' ') {
                let value = value
                    .parse::<u64>()
                    .map_err(|_| AtlasError::Internal(format!("a bad accounting line: {line}")))?;
                accounts.push((key.to_owned(), value));
            }
        } else if line == "END" {
            finished = true;
        }
    }
    drop(input);
    let status = child.wait().map_err(|e| io_error(&e))?;
    if !finished || !status.success() {
        return Err(AtlasError::Internal(format!(
            "the child for {houses} houses did not finish"
        )));
    }
    Ok((stages, accounts))
}

fn print_stages(entities: usize, runs: &[Vec<(String, f64)>]) {
    println!();
    println!("== {entities} entities; working set of a fresh child process (MB), {RUNS} runs ==");
    println!(
        "{:<50} {:>10} {:>10} {:>10}   runs",
        "stage", "median", "min", "max"
    );
    let Some(first) = runs.first() else {
        return;
    };
    for (index, (name, _)) in first.iter().enumerate() {
        let mut values: Vec<f64> = runs
            .iter()
            .filter_map(|run| run.get(index).map(|(_, mb)| *mb))
            .collect();
        values.sort_by(f64::total_cmp);
        let median = values.get(values.len() / 2).copied().unwrap_or(f64::NAN);
        let min = values.first().copied().unwrap_or(f64::NAN);
        let max = values.last().copied().unwrap_or(f64::NAN);
        let each: Vec<String> = values.iter().map(|v| format!("{v:.1}")).collect();
        println!(
            "{name:<50} {median:>10.1} {min:>10.1} {max:>10.1}   {}",
            each.join(" ")
        );
    }
}

/// Looks up an accounting value by key (0 when absent).
fn get(accounts: &Accounts, key: &str) -> f64 {
    accounts
        .iter()
        .find(|(k, _)| k == key)
        .map_or(0.0, |(_, v)| *v as f64)
}

fn print_per_entity(entities: usize, accounts: &Accounts, runs: &[Vec<(String, f64)>]) {
    let per = |bytes: f64| bytes / entities as f64;
    println!();
    println!("== {entities} entities; bytes per entity, from the accounting of the first run ==");
    let rows = [
        ("components in use", get(accounts, "column bytes in use")),
        ("label strings (heap)", get(accounts, "label heap bytes")),
        (
            "entity identifiers in use",
            get(accounts, "entity list bytes in use"),
        ),
        (
            "unused capacity (columns, lists, empty chunks)",
            get(accounts, "unused capacity bytes"),
        ),
        ("change marks", get(accounts, "change mark bytes")),
        ("chunk structures", get(accounts, "chunk structure bytes")),
        (
            "archetype structures",
            get(accounts, "archetype structure bytes"),
        ),
        (
            "identifier index and locations",
            get(accounts, "index bytes"),
        ),
        ("archetype lookup", get(accounts, "archetype index bytes")),
    ];
    let mut world_total = 0.0;
    for (name, bytes) in rows {
        world_total += bytes;
        println!("{name:<50} {:>10.1}", per(bytes));
    }
    println!("{:<50} {:>10.1}", "World, layers total", per(world_total));
    println!(
        "{:<50} {:>10.1}",
        "  of which empty chunks (allocated)",
        per(get(accounts, "empty chunk capacity bytes"))
    );
    let flat = get(accounts, "flat table bytes");
    let copies = get(accounts, "cache copies bytes");
    let document = get(accounts, "scene document bytes");
    let library = get(accounts, "prefab library bytes");
    println!("{:<50} {:>10.1}", "flat table (estimate)", per(flat));
    println!(
        "{:<50} {:>10.1}",
        "cache copies of scene and library (estimate)",
        per(copies)
    );
    println!(
        "{:<50} {:>10.1}",
        "parsed scene document (estimate)",
        per(document)
    );
    println!("{:<50} {:>10.1}", "prefab library (estimate)", per(library));

    // Working-set deltas: after propagate against the baseline, and what the drops returned.
    let ws = |key: &str| {
        runs.first()
            .and_then(|run| run.iter().find(|(n, _)| n.starts_with(key)))
    };
    let ws_mb = |key: &str| ws(key).map_or(f64::NAN, |(_, mb)| *mb);
    let baseline = ws_mb("baseline");
    let after_propagate = ws_mb("after propagate");
    let after_cache = ws_mb("after dropping the cache");
    let world_only = ws_mb("World only");
    let delta_bytes = (after_propagate - baseline) * 1024.0 * 1024.0;
    let accounted = world_total + flat + copies + document + library;
    println!();
    println!(
        "working-set delta, propagate against baseline: {:.1} MB = {:.1} bytes per entity",
        after_propagate - baseline,
        per(delta_bytes)
    );
    println!(
        "accounted (World + flat + cache copies + document + library): {:.1} bytes per entity",
        per(accounted)
    );
    println!(
        "unexplained remainder (delta minus accounted): {:.1} bytes per entity",
        per(delta_bytes - accounted)
    );
    println!(
        "after dropping the cache: {:.1} MB returned to the system, estimate of the flat table and copies: {:.1} MB",
        after_propagate - after_cache,
        (flat + copies) / (1024.0 * 1024.0)
    );
    println!(
        "World only against baseline: {:.1} bytes per entity; World layers alone: {:.1}",
        per((world_only - baseline) * 1024.0 * 1024.0),
        per(world_total)
    );
}

/// Free physical memory in gigabytes (Windows, PowerShell); 0 when it cannot be read, so the
/// largest size is then not run.
fn free_memory_gb() -> f64 {
    let output = Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            "(Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory",
        ])
        .output();
    let Ok(output) = output else {
        return 0.0;
    };
    let text = String::from_utf8_lossy(&output.stdout);
    text.trim()
        .parse::<f64>()
        .map_or(0.0, |kb| kb / (1024.0 * 1024.0))
}

/// The working set of a process in megabytes (Windows `tasklist`), if it can be read.
fn working_set_mb(pid: u32) -> Option<f64> {
    let filter = format!("PID eq {pid}");
    let output = Command::new("tasklist")
        .args(["/FI", &filter, "/FO", "CSV", "/NH"])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let line = text.lines().next()?;
    let usage = line.rsplit("\",\"").next()?;
    let digits: String = usage.chars().filter(char::is_ascii_digit).collect();
    let kilobytes: f64 = digits.parse().ok()?;
    Some(kilobytes / 1024.0)
}
