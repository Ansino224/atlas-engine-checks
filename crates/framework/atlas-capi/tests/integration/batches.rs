//! The rules of a batch: nobody sees where one was cut, a row that fails leaves nothing, and a
//! call that others can see ends it.

use std::cell::RefCell;
use std::sync::Mutex;

use atlas_core::{Result, Severity};
use atlas_ecs::{Entity, World};
use atlas_reflect::Reflect;
use atlas_script::{
    entity_id, AnimCall, AnimParams, EntitySinks, GameValue, GameValues, ScriptHost, ScriptLog,
    SpawnCall, Spawner, LINES_PER_TICK,
};
use atlas_script_native::LeafType::{Bool, F32, F64, I32};
use atlas_script_native::{call_at, find_call};

use crate::support::{
    call, codes, component, last_error, parallel, real, script, system, text, tick, whole, yes,
    Leaf, Row, Speed, Spot,
};

const SPEED: [Leaf; 1] = [("x", F64, false)];
const SPOT: [Leaf; 4] = [
    ("x", F64, true),
    ("small", F32, true),
    ("count", I32, true),
    ("on", Bool, true),
];

fn both() -> Vec<atlas_capi::AtlasComponent> {
    vec![
        component("Speed", false, &SPEED),
        component("Spot", true, &SPOT),
    ]
}

/// What the scripts asked for, in the order it came.
#[derive(Default)]
struct Heard {
    lines: RefCell<Vec<String>>,
    values: RefCell<Vec<(String, GameValue)>>,
}

impl Heard {
    fn sinks(&self) -> EntitySinks<'_> {
        EntitySinks {
            anims: Some(self),
            values: Some(self),
            spawns: Some(self),
            log: Some(self),
            ..EntitySinks::default()
        }
    }

    fn push(&self, line: String) {
        self.lines.borrow_mut().push(line);
    }

    /// The requests; the lines of the log are written before the batch ends.
    fn requests(&self) -> Vec<String> {
        let lines = self.lines.borrow();
        lines
            .iter()
            .filter(|l| !l.starts_with("log"))
            .cloned()
            .collect()
    }

    fn log(&self) -> Vec<String> {
        let lines = self.lines.borrow();
        lines
            .iter()
            .filter(|l| l.starts_with("log"))
            .cloned()
            .collect()
    }
}

impl AnimParams for Heard {
    fn send(&self, entity: Option<Entity>, calls: Vec<AnimCall>) {
        self.push(format!("anim {:?} {calls:?}", entity.map(entity_id)));
    }
}

impl GameValues for Heard {
    fn value(&self, name: &str) -> Option<GameValue> {
        let values = self.values.borrow();
        values
            .iter()
            .rev()
            .find(|(of, _)| of == name)
            .map(|(_, value)| *value)
    }

    fn count(&self) -> usize {
        self.values.borrow().len()
    }

    fn send(&self, writes: Vec<(String, GameValue)>) {
        self.push(format!("value {writes:?}"));
        self.values.borrow_mut().extend(writes);
    }
}

impl ScriptLog for Heard {
    fn enabled(&self, _: Severity, _: &str) -> bool {
        true
    }

    fn write(&self, level: Severity, category: &str, entity: Option<Entity>, text: &str) {
        let entity = entity.map(entity_id);
        self.push(format!("log {level:?} {category} {entity:?} {text}"));
    }
}

impl Spawner for Heard {
    fn size(&self, _: &str, _: usize) -> Option<usize> {
        Some(1)
    }

    fn next_id(&self, _: usize) -> i64 {
        77
    }

    fn carry_out(&self, world: &mut World, spawns: Vec<SpawnCall>, gone: Vec<i64>) -> Result<()> {
        self.push(format!("spawn {} gone {gone:?}", spawns.len()));
        for spawn in spawns {
            world.spawn((
                Spot::default(),
                Speed {
                    x: spawn.position[0],
                },
            ))?;
        }
        let mut all: Vec<Entity> = world.iter_entities().collect();
        all.retain(|entity| gone.contains(&entity_id(*entity)));
        for entity in all {
            world.despawn(entity);
        }
        Ok(())
    }
}

thread_local! {
    /// The entity of every body that ran on this thread, in order.
    static RAN: RefCell<Vec<i64>> = const { RefCell::new(Vec::new()) };
}

fn refused(_: i32) -> (String, u32) {
    (String::new(), 3)
}

/// Moves, writes a line and asks for an animation; every fifth sets a value the next ones read,
/// every seventh fails after all of it.
fn mixed(row: Row) -> crate::support::Fails {
    RAN.with_borrow_mut(|ran| ran.push(row.entity()));
    let count: i32 = row.get(3);
    row.set(1, row.get::<f64>(1) + row.get::<f64>(0) * row.dt());
    row.set(2, row.get::<f32>(2) + 0.5);
    row.set(4, u8::from(row.get::<u8>(4) == 0));
    let number = whole(i64::from(count));
    let words = row
        .call("text.of_int", "i64>text", &[number])
        .map_err(refused)?;
    row.call("log.info", "text>", &[words]).map_err(refused)?;
    if count % 3 == 0 {
        let args = [text("speed"), real(f64::from(count))];
        row.call("animation.set_number", "name,f64>", &args)
            .map_err(refused)?;
    }
    if count % 5 == 0 {
        let before = row.call("values.number", "name>f64", &[text("sum")]);
        let before = f64::from_bits(before.map_err(refused)?.bits);
        let args = [text("sum"), real(before + f64::from(count))];
        let taken = row.call("values.set_number", "name,f64>bool", &args);
        assert_eq!(taken.map_err(refused)?.bits, 1);
        row.set(1, before);
    }
    row.set(3, count + 1);
    if count % 7 == 6 {
        return Err((format!("seven at {count}"), 12));
    }
    Ok(())
}

script!(mixed_tick, |row| mixed(row));

/// So many entities in three kinds of storage, in an order that is not that of the storage.
fn crowd(count: i32) -> World {
    let mut world = World::new();
    let mut gone = Vec::new();
    for i in 0..count {
        let x = f64::from(i);
        let spot = Spot {
            x,
            count: i,
            ..Spot::default()
        };
        let speed = Speed { x: x / 8.0 };
        match i % 4 {
            1 => world.spawn((spot,)).inspect(|e| gone.push(*e)),
            2 => world.spawn((speed, spot, Tag(1))),
            _ => world.spawn((spot, speed)),
        }
        .unwrap();
    }
    // What leaves a hole is filled by the last row, so a row does not follow its entity.
    for entity in gone.into_iter().step_by(3) {
        world.despawn(entity);
    }
    world
}

#[derive(Clone, Copy, Debug, Default)]
struct Tag(#[expect(dead_code, reason = "another storage")] u8);

/// Every number of every entity.
fn world_bits(world: &World) -> Vec<(Entity, Vec<u64>)> {
    let mut entities: Vec<Entity> = world.iter_entities().collect();
    entities.sort_unstable();
    let bits = |entity: Entity| {
        let spot = world.get::<Spot>(entity);
        let spot = (0..4).filter_map(|at| spot?.bits(&[at]));
        spot.collect()
    };
    entities
        .into_iter()
        .map(|entity| (entity, bits(entity)))
        .collect()
}

/// What two ticks of `mixed` leave with at most `rows` entities in a batch.
type Left = (
    Vec<(Entity, Vec<u64>)>,
    Vec<String>,
    Vec<String>,
    Vec<String>,
    Vec<i64>,
);

fn mixed_with(rows: usize) -> Left {
    let mut system = system(vec![script("mixed.native", both(), mixed_tick)]).rows(rows);
    let (mut world, heard) = (crowd(1000), Heard::default());
    RAN.take();
    let mut failures = Vec::new();
    for _ in 0..2 {
        let failed = tick(&mut system, 1, &mut world, heard.sinks());
        failures.extend(failed.iter().map(|f| format!("{:?} {}", f.entity, f.error)));
    }
    let requests = heard.requests();
    (
        world_bits(&world),
        requests,
        heard.log(),
        failures,
        RAN.take(),
    )
}

#[test]
fn batches_of_1_7_and_256_give_one_world() {
    let one = mixed_with(1);
    assert!(
        one.1.len() > 200 && one.3.len() > 100,
        "{} {}",
        one.1.len(),
        one.3.len()
    );
    for rows in [7, 256] {
        assert_eq!(mixed_with(rows), one, "{rows}");
    }
}

#[test]
fn a_failed_row_changes_nothing_and_asks_for_nothing() {
    let mut system = system(vec![script("mixed.native", both(), mixed_tick)]);
    let mut world = World::new();
    let of = |count| Spot {
        count,
        ..Spot::default()
    };
    // 6 fails; so does 90, which asks for an animation and sets a value.
    let entities = [6, 7, 90, 8, 5].map(|n| world.spawn((of(n), Speed { x: 1.0 })).unwrap());
    let heard = Heard::default();
    let failures = tick(&mut system, 1, &mut world, heard.sinks());
    let failed = |entity| (Some(entity), "ATL-CAPI-0010".to_owned());
    assert_eq!(codes(&failures), [failed(entities[0]), failed(entities[2])]);
    let said = failures[1].error.to_diagnostic();
    assert_eq!(
        said.message,
        "mixed.native:12: The script failed: seven at 90"
    );
    let context = |key: &str| {
        let mut all = said.context.iter();
        all.find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    };
    assert_eq!(
        (context("script"), context("line")),
        (Some("mixed.native"), Some("12"))
    );
    for (entity, count) in [(entities[0], 6), (entities[2], 90)] {
        assert_eq!(world.get::<Spot>(entity), Some(&of(count)));
    }
    assert_eq!(world.get::<Spot>(entities[3]).unwrap().count, 9);
    assert_eq!(heard.requests(), ["value [(\"sum\", Number(5.0))]"]);
    // The log is not the simulation: a line stays, as in the other languages.
    assert_eq!(heard.log().len(), 5);
}

#[test]
fn a_failed_row_goes_on_from_the_next_and_none_runs_twice() {
    let mut system = system(vec![script("mixed.native", both(), mixed_tick)]);
    let mut world = crowd(600);
    RAN.take();
    let failures = tick(&mut system, 1, &mut world, EntitySinks::default());
    let ran = RAN.take();
    let mut sorted = ran.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(ran, sorted, "in entity order, each once");
    let with_both = world_bits(&world).into_iter();
    let with_both = with_both
        .filter(|(e, _)| world.get::<Speed>(*e).is_some())
        .count();
    assert_eq!(ran.len(), with_both);
    assert!(failures.len() > 50);
}

script!(despawns, |row| {
    // Seen before the call: what the rows before it wrote is in the world by then.
    RAN.with_borrow_mut(|ran| ran.push(row.entity()));
    row.set(1, 5.0_f64);
    let count: i32 = row.get(3);
    if count == 2 {
        let next = whole(row.entity() + 1);
        let gone = row
            .call("scene.despawn", "i64>bool", &[next])
            .map_err(refused)?;
        assert_eq!(gone.bits, 1);
        let at = [text("ball"), real(3.0), real(0.0), real(0.0)];
        let made = row
            .call("scene.spawn", "name,f64,f64,f64>i64", &at)
            .map_err(refused)?;
        assert_eq!(made.bits, 77);
        // The row is the last one now.
        #[expect(unsafe_code, reason = "a module reads its batch through a pointer")]
        // SAFETY: the batch the engine gave.
        let count = unsafe { (*row.batch).count };
        assert_eq!(count as usize, row.at + 1);
    }
    Ok(())
});

/// Looks at the world when its request comes.
struct Watcher {
    heard: Heard,
    seen: RefCell<Vec<f64>>,
}

impl Spawner for Watcher {
    fn size(&self, prefab: &str, queued: usize) -> Option<usize> {
        self.heard.size(prefab, queued)
    }

    fn next_id(&self, nth: usize) -> i64 {
        self.heard.next_id(nth)
    }

    fn carry_out(&self, world: &mut World, spawns: Vec<SpawnCall>, gone: Vec<i64>) -> Result<()> {
        let mut all: Vec<Entity> = world.iter_entities().collect();
        all.sort_unstable();
        let x = |entity: &Entity| world.get::<Spot>(*entity).unwrap().x;
        self.seen.borrow_mut().extend(all.iter().map(x));
        self.heard.carry_out(world, spawns, gone)
    }
}

#[test]
fn a_single_call_ends_its_batch_after_its_row() {
    let mut system = system(vec![script("despawns.native", both(), despawns)]);
    let mut world = World::new();
    let entities: Vec<Entity> = (0..6)
        .map(|count| {
            let spot = Spot {
                count,
                ..Spot::default()
            };
            world.spawn((spot, Speed::default())).unwrap()
        })
        .collect();
    let watcher = Watcher {
        heard: Heard::default(),
        seen: RefCell::default(),
    };
    let sinks = EntitySinks {
        spawns: Some(&watcher),
        ..EntitySinks::default()
    };
    RAN.take();
    assert!(tick(&mut system, 1, &mut world, sinks).is_empty());
    // The rows up to the one that asked are stored; those after it did not run yet.
    assert_eq!(*watcher.seen.borrow(), [5.0, 5.0, 5.0, 0.0, 0.0, 0.0]);
    // The fourth is gone and does not run; nor does the one that was made meanwhile.
    let ids: Vec<i64> = entities.iter().map(|e| entity_id(*e)).collect();
    assert_eq!(RAN.take(), [ids[0], ids[1], ids[2], ids[4], ids[5]]);
    assert!(!world.is_alive(entities[3]));
    let x = |at: usize| world.get::<Spot>(entities[at]).unwrap().x;
    assert_eq!([x(0), x(1), x(2), x(4), x(5)], [5.0; 5]);
    // The next tick finds all of them again.
    let failures = tick(&mut system, 1, &mut world, sinks);
    assert_eq!((failures.len(), RAN.take().len()), (0, 6));
}

script!(rewrites, |row| {
    row.set(1, row.get::<f64>(1));
    row.set(2, row.get::<f32>(2));
    row.set(3, row.get::<i32>(3).min(100));
    Ok(())
});

#[test]
fn an_equal_column_marks_no_change() {
    for threads in [1, 4] {
        let of = script("rewrites.native", both(), rewrites);
        let of = if threads > 1 { parallel(of) } else { of };
        let mut system = system(vec![of]);
        let mut world = crowd(80);
        let id = std::any::TypeId::of::<Spot>();
        let ticks = |world: &World| -> Vec<u64> {
            let mut all: Vec<Entity> = world.iter_entities().collect();
            all.sort_unstable();
            all.iter()
                .map(|e| world.changed_tick_id(*e, id).unwrap())
                .collect()
        };
        world.advance_tick();
        let before = ticks(&world);
        assert!(tick(&mut system, threads, &mut world, EntitySinks::default()).is_empty());
        assert_eq!(ticks(&world), before);
        // One number over the hundred: only its storage changed.
        let moves = |entity: &Entity| world.get::<Speed>(*entity).is_some();
        let one = world.iter_entities().find(moves).unwrap();
        world.get_mut::<Spot>(one).unwrap().count = 200;
        world.advance_tick();
        let before = ticks(&world);
        assert!(tick(&mut system, threads, &mut world, EntitySinks::default()).is_empty());
        let after = ticks(&world);
        let changed = before.iter().zip(&after).filter(|(a, b)| a != b).count();
        assert!((1..before.len()).contains(&changed), "{changed}");
        assert_eq!(world.get::<Spot>(one).unwrap().count, 100);
    }
}

script!(wrong_flag, |row| {
    row.set(1, 1.0_f64);
    row.set(4, if row.get::<i32>(3) == 1 { 7_u8 } else { 1 });
    Ok(())
});

#[test]
fn a_yes_or_no_of_seven_fails_its_row_alone() {
    let mut system = system(vec![script("wrong_flag.native", both(), wrong_flag)]);
    let mut world = World::new();
    let entities = [0, 1, 2].map(|count| {
        let spot = Spot {
            count,
            ..Spot::default()
        };
        world.spawn((spot, Speed::default())).unwrap()
    });
    let failures = tick(&mut system, 1, &mut world, EntitySinks::default());
    assert_eq!(
        codes(&failures),
        [(Some(entities[1]), "ATL-SCR-0083".to_owned())]
    );
    assert!(failures[0].error.to_string().contains("`Spot.on`"));
    let of = |at: usize| *world.get::<Spot>(entities[at]).unwrap();
    // Not even the column that was right.
    assert_eq!((of(1).x, of(1).on), (0.0, false));
    assert_eq!([(of(0).x, of(0).on), (of(2).x, of(2).on)], [(1.0, true); 2]);
}

static THREADS: Mutex<Vec<std::thread::ThreadId>> = Mutex::new(Vec::new());

script!(where_it_runs, |row| {
    let mut threads = THREADS.lock().unwrap();
    threads.push(std::thread::current().id());
    row.set(3, row.get::<i32>(3) + 1);
    Ok(())
});

#[test]
fn a_serial_script_never_runs_on_two_threads() {
    let mut system = system(vec![script("where.native", both(), where_it_runs)]);
    assert!(!system.writes_only_its_entity());
    let mut world = World::new();
    let row = |i: usize| (Spot::default(), Speed { x: i as f64 });
    let many = 2 * atlas_ecs::CHUNK_CAPACITY + 9;
    world.spawn_batch((0..many).map(row)).unwrap();
    assert!(tick(&mut system, 4, &mut world, EntitySinks::default()).is_empty());
    let here = std::thread::current().id();
    let threads = THREADS.lock().unwrap();
    assert!(threads.len() == many && threads.iter().all(|id| *id == here));
}

script!(on_workers, |row| {
    let count: i32 = row.get(3);
    let held = row
        .call("input.down", "name>bool", &[text("jump")])
        .map_err(refused)?;
    assert_eq!(held.bits, 1);
    row.set(1, row.get::<f64>(1) + row.get::<f64>(0));
    let args = [text("run"), yes(count % 2 == 0)];
    row.call("animation.set_flag", "name,bool>", &args)
        .map_err(refused)?;
    let words = row.call("text.of_int", "i64>text", &[whole(row.entity())]);
    row.call(
        "log.debug",
        "name,text>",
        &[text("ai"), words.map_err(refused)?],
    )
    .map_err(refused)?;
    if count % 97 == 96 {
        return Err(("a prime".to_owned(), 0));
    }
    if count == 50 {
        row.call(
            "values.set_number",
            "name,f64>bool",
            &[text("sum"), real(1.0)],
        )
        .map_err(refused)?;
    }
    Ok(())
});

#[test]
fn a_parallel_script_leaves_the_same_on_any_number_of_threads() {
    let run = |threads: usize| {
        let of = parallel(script("workers.native", both(), on_workers));
        let mut system = system(vec![of]);
        assert!(system.writes_only_its_entity());
        let mut world = World::new();
        for i in 0..3 * atlas_ecs::CHUNK_CAPACITY as i32 {
            let spot = Spot {
                count: i,
                ..Spot::default()
            };
            world.spawn((spot, Speed { x: f64::from(i) })).unwrap();
        }
        // Holes, so that the rows are not in entity order.
        let holes: Vec<Entity> = world.iter_entities().step_by(501).collect();
        for entity in holes {
            world.despawn(entity);
        }
        let heard = Heard::default();
        let failures = tick(&mut system, threads, &mut world, heard.sinks());
        let codes: Vec<String> = failures
            .iter()
            .map(|f| format!("{:?} {}", f.entity, f.error))
            .collect();
        (world_bits(&world), heard.requests(), heard.log(), codes)
    };
    let one = run(1);
    assert_eq!(run(4), one);
    let (_, requests, log, failures) = one;
    assert!(requests.len() > 10_000 && log.len() == requests.len() + failures.len());
    // The fiftieth asked for what a parallel script may not have.
    let refused = failures
        .iter()
        .filter(|f| f.contains("ATL-CAPI-0009"))
        .count();
    assert_eq!(refused, 1, "{failures:?}");
    assert!(failures.len() > 100);
}

script!(writes_a_line, |row| {
    row.call("log.info", "text>", &[text("here")])
        .map_err(refused)?;
    Ok(())
});

#[test]
fn a_parallel_script_over_the_log_limit_keeps_the_lines_of_its_first_entities() {
    let of = parallel(script("lines.native", both(), writes_a_line));
    let mut world = World::new();
    let spawn = |_| world.spawn((Spot::default(), Speed::default())).unwrap();
    let entities: Vec<Entity> = (0..600).map(spawn).collect();
    // The last entity takes the row of the first one.
    world.despawn(entities[0]);
    let heard = Heard::default();
    let failures = tick(&mut system(vec![of]), 2, &mut world, heard.sinks());
    assert!(failures.is_empty(), "{failures:?}");
    let log = heard.log();
    assert_eq!(log.len(), 599, "what the log leaves out is still counted");
    for (line, entity) in log.iter().zip(&entities[1..=LINES_PER_TICK]) {
        let id = format!("{:?}", Some(entity_id(*entity)));
        assert!(line.contains(&id), "{line} is not of {id}");
    }
}

script!(pure, |row| {
    let same = |name, shape, args: &[_], expected: f64| {
        let answer = row.call(name, shape, args).unwrap();
        assert_eq!(
            f64::from_bits(answer.bits).to_bits(),
            expected.to_bits(),
            "{name}"
        );
    };
    same("tick.length", ">f64", &[], 0.1);
    same(
        "math.sin",
        "f64>f64",
        &[real(1.25)],
        atlas_math::det::sin(1.25),
    );
    let odd = f64::from_bits(0xfff8_0000_0000_0077);
    same(
        "math.abs",
        "f64>f64",
        &[real(odd)],
        f64::from_bits(atlas_math::one_nan_bits(odd)),
    );
    let low = row
        .call("math.min", "i32,i32>i32", &[whole(-3), whole(4)])
        .unwrap();
    assert_eq!(low.bits.cast_signed(), -3);
    // The table, for each name and shape, is the row the other languages have.
    let id = find_call("math.sin", "f64>f64");
    assert_eq!(call_at(id).unwrap().flat, "sin");
    Ok(())
});

#[test]
fn a_call_by_name_answers_as_the_script_call() {
    let mut system = system(vec![script("pure.native", Vec::new(), pure)]);
    let failures = tick(&mut system, 1, &mut World::new(), EntitySinks::default());
    assert!(failures.is_empty(), "{failures:?}");
}

script!(once, |row| {
    assert_eq!((row.at, row.entity()), (0, atlas_script_native::NO_ENTITY));
    let args = [text("runs"), real(1.0)];
    row.call("values.set_number", "name,f64>bool", &args)
        .map_err(refused)?;
    Ok(())
});

#[test]
fn a_script_without_components_runs_once_for_no_entity() {
    let mut system = system(vec![script("once.native", Vec::new(), once)]);
    let (mut world, heard) = (crowd(5), Heard::default());
    assert!(tick(&mut system, 4, &mut world, heard.sinks()).is_empty());
    assert_eq!(heard.requests(), ["value [(\"runs\", Number(1.0))]"]);
}

script!(asks_wrongly, |row| {
    let count: i32 = row.get(3);
    let (name, shape, args): (_, _, &[_]) = match count {
        0 => ("math.sin", "f32>f64", &[real(1.0)]),
        1 => ("math.sin", "f64>f64", &[whole(1)]),
        2 => ("nothing.here", ">", &[]),
        _ => ("math.sin", "f64>f64", &[]),
    };
    let status = row.call(name, shape, args).unwrap_err();
    let words = last_error();
    let (code, expected) = match count {
        0 | 2 => ("ATL-CAPI-0014", -2),
        _ => ("ATL-CAPI-0006", -1),
    };
    assert_eq!(status, expected, "{words}");
    assert!(words.starts_with(code), "{words}");
    // The frame serves on after a refusal.
    row.call("tick.length", ">f64", &[]).unwrap();
    // No words of its own: the failure is the call that was refused.
    Err((String::new(), 40 + count as u32))
});

#[test]
fn a_call_with_a_wrong_shape_is_refused_by_name() {
    let mut system = system(vec![script("asks.native", both(), asks_wrongly)]);
    let mut world = World::new();
    for count in 0..4 {
        let spot = Spot {
            count,
            ..Spot::default()
        };
        world.spawn((spot, Speed::default())).unwrap();
    }
    let failures = tick(&mut system, 1, &mut world, EntitySinks::default());
    let words: Vec<String> = failures.iter().map(|f| f.error.to_string()).collect();
    assert_eq!(words.len(), 4);
    assert!(
        words[0].starts_with("ATL-CAPI-0014: asks.native:40: "),
        "{words:?}"
    );
    assert!(
        words[1].contains("math.sin") && words[1].contains("a whole number"),
        "{words:?}"
    );
    assert!(words[3].contains("1 arguments"), "{words:?}");
}

#[test]
fn a_script_that_may_not_make_a_call_is_refused_by_name() {
    use atlas_script::{Bindings, Budgets, Permission, Permissions};
    let module = crate::support::load(
        crate::support::description(vec![script("pure.native", Vec::new(), once)]),
        0,
    );
    let sheet = crate::support::give("here", module.unwrap());
    let text = sheet.to_text().unwrap();
    let allowed = Permissions::PROJECT.without(Permission::Values);
    let bindings = Bindings::from_registry(&crate::support::types()).with_permissions(allowed);
    let load = crate::support::HERE.load;
    let mut system = load("pure.native", &text, &bindings, &Budgets::default()).unwrap();
    let failures = tick(&mut *system, 1, &mut World::new(), EntitySinks::default());
    assert_eq!(codes(&failures), [(None, "ATL-SCR-0078".to_owned())]);
    // Outside a script there is no frame at all.
    assert_eq!(call(0, 0, "tick.length", ">f64", &[]).unwrap_err(), -10);
}
