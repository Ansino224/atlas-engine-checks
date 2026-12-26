//! Scripts that write only their own entity (SRT-2): they run by chunks on every worker, and
//! give the world, the failures, the log lines and the requests of one thread, in entity order.

use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

use atlas_core::{AtlasError, Result, Severity};
use atlas_ecs::{Entity, JobSystem, World, CHUNK_CAPACITY};
use atlas_reflect::{
    Describe, FieldInfo, Reflect, TypeInfo, TypeRegistry, Value as Data, WordDigest,
};
use atlas_script::{
    ActionState, AnimCall, AnimParams, Behaviours, Bindings, EntitySinks, Frame, ScriptHost,
    ScriptLog, CALLS, LINES_PER_TICK,
};
use atlas_script_as::ScriptSystem;

use super::{load, mover, types, Mover, Tag};

/// A guard against a hang only: how long a thread waits to see another one in the script.
const HANG: Duration = Duration::from_mins(5);

/// What makes any entry run on one thread, without a change to what it does.
const ONE_THREAD: &str = "if (m.count == -99) { despawn(1); }";

fn held(name: &str) -> ActionState {
    ActionState {
        value: name.len() as f64 / 8.0,
        down: name == "jump",
        pressed: false,
        released: false,
    }
}

fn frame() -> Frame<'static> {
    Frame {
        dt: 0.25,
        actions: &held,
        screens: None,
        sounds: None,
        saves: None,
    }
}

/// A log line: its level, its category, its entity and its text.
type Line = (Severity, String, Option<Entity>, String);

/// The lines and the animation requests of a run, in the order it gave them.
#[derive(Default)]
struct Heard {
    lines: RefCell<Vec<Line>>,
    anims: RefCell<Vec<(Option<Entity>, Vec<AnimCall>)>>,
}

impl ScriptLog for Heard {
    fn enabled(&self, _: Severity, _: &str) -> bool {
        true
    }

    fn write(&self, level: Severity, category: &str, entity: Option<Entity>, text: &str) {
        let line = (level, category.to_owned(), entity, text.to_owned());
        self.lines.borrow_mut().push(line);
    }
}

impl AnimParams for Heard {
    fn send(&self, entity: Option<Entity>, calls: Vec<AnimCall>) {
        self.anims.borrow_mut().push((entity, calls));
    }
}

/// Everything a run leaves, to compare two of them.
#[derive(Debug, PartialEq)]
struct Left {
    failures: Vec<(Option<Entity>, String)>,
    lines: Vec<Line>,
    anims: Vec<(Option<Entity>, Vec<AnimCall>)>,
    digest: u64,
}

/// The digest of every entity's values, in entity order.
fn digest(world: &World, types: &TypeRegistry) -> u64 {
    let mut entities: Vec<Entity> = world.iter_entities().collect();
    entities.sort_unstable();
    let mut digest = WordDigest::new(0);
    for e in entities {
        digest.word(u64::from(e.index()));
        types.for_each_component(world, e, |_, value: &dyn Reflect| value.visit(&mut digest));
    }
    digest.finish()
}

/// Entities in several chunks of two archetypes, some rows out of entity order.
fn crowd() -> World {
    let mut world = World::new();
    let mut entities = Vec::new();
    let first = i32::try_from(CHUNK_CAPACITY).unwrap();
    for i in 0..first + 700 {
        let m = mover(f64::from(i) * 0.37, f64::from(i) - 1500.5, i % 7);
        entities.push(world.spawn((m,)).unwrap());
    }
    for i in 0..first + 300 {
        let m = mover(f64::from(i) * 0.11, 3.0, i % 5);
        let tag = Tag {
            level: (i % 3).cast_unsigned(),
        };
        entities.push(world.spawn((m, tag)).unwrap());
    }
    for e in entities.iter().step_by(97) {
        assert!(world.despawn(*e));
    }
    for i in 0..40 {
        world.spawn((mover(1.0, 2.0, i % 6),)).unwrap();
    }
    world
}

/// Runs `text` for `ticks` over [`crowd`] on `threads` workers.
fn left(text: &str, threads: usize, ticks: usize) -> Left {
    let (types, jobs) = (types(), JobSystem::new(threads).unwrap());
    let (mut system, mut world, heard) = (load(text), crowd(), Heard::default());
    let mut failures = Vec::new();
    for _ in 0..ticks {
        let sinks = EntitySinks {
            anims: Some(&heard),
            log: Some(&heard),
            ..EntitySinks::default()
        };
        let failed = system.run_on(&jobs, &mut world, &types, &frame(), sinks);
        failures.extend(failed.into_iter().map(|f| (f.entity, f.error.to_string())));
        world.advance_tick();
    }
    Left {
        failures,
        lines: heard.lines.into_inner(),
        anims: heard.anims.into_inner(),
        digest: digest(&world, &types),
    }
}

/// The threads that read a [`Meeting`].
#[derive(Debug, Default)]
struct Seen(Mutex<HashSet<ThreadId>>);

impl Seen {
    fn count(&self) -> usize {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).len()
    }
}

/// A component read only by name, whose read waits until a second thread reads another one.
#[derive(Clone, Debug, Default)]
struct Meeting {
    x: f64,
    seen: Arc<Seen>,
    wait: bool,
}

impl Reflect for Meeting {
    fn to_value(&self) -> Data {
        Data::Struct(vec![("x".to_owned(), self.x.to_value())])
    }

    fn apply(&mut self, _: &Data) -> Result<()> {
        Ok(())
    }

    fn field(&self, name: &str) -> Option<&dyn Reflect> {
        let mut seen = self.seen.0.lock().unwrap();
        seen.insert(std::thread::current().id());
        drop(seen);
        let deadline = Instant::now() + HANG;
        while self.wait && self.seen.count() < 2 && Instant::now() < deadline {
            std::thread::yield_now();
        }
        (name == "x").then_some(&self.x)
    }

    fn field_mut(&mut self, name: &str) -> Option<&mut dyn Reflect> {
        (name == "x").then_some(&mut self.x)
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

impl Describe for Meeting {
    fn type_info() -> TypeInfo {
        TypeInfo::new("Meeting", vec![FieldInfo::new("x", "f64")])
    }
}

/// How many threads ran `text` over two chunks of [`Meeting`], and whether it is a script of
/// its own entity.
fn threads_of(text: &str, wait: bool) -> (usize, bool) {
    let mut types = TypeRegistry::new();
    types.register_component::<Meeting>().unwrap();
    let bindings = Bindings::from_registry(&types);
    let mut system = ScriptSystem::load("meet.as", text, &bindings).unwrap();
    let mut world = World::new();
    let seen = Arc::new(Seen::default());
    let row = Meeting {
        x: 1.0,
        seen: Arc::clone(&seen),
        wait,
    };
    let rows = (0..2 * CHUNK_CAPACITY).map(|_| (row.clone(),));
    let entities = world.spawn_batch(rows).unwrap();
    let jobs = JobSystem::new(4).unwrap();
    // As a run calls it, through the trait.
    let host: &mut dyn ScriptHost = &mut system;
    let failed = host.run_tick(&jobs, &mut world, &types, &frame(), EntitySinks::default());
    assert!(failed.is_empty(), "{failed:?}");
    for e in entities {
        assert_eq!(world.get::<Meeting>(e).unwrap().x, 2.0);
    }
    (seen.count(), system.writes_only_its_entity())
}

#[test]
fn a_script_of_its_own_entity_runs_in_parallel() {
    let (threads, own) = threads_of("void tick(Meeting& m) { m.x += 1.0; }", true);
    assert!(own);
    assert!(threads >= 2, "{threads} threads");
}

#[test]
fn a_module_variable_write_keeps_one_thread() {
    // Through a function it calls, so the whole call graph counts.
    let text = "int calls = 0;
        void count() { calls += 1; }
        void tick(Meeting& m) { count(); m.x += 1.0; }";
    assert_eq!(threads_of(text, false), (1, false));

    let numbered = "int calls = 0; void tick(Mover& m) { calls += 1; m.count = calls; }";
    let (types, jobs) = (types(), JobSystem::new(4).unwrap());
    let (mut system, mut world) = (load(numbered), crowd());
    let sinks = EntitySinks::default();
    let failed = system.run_on(&jobs, &mut world, &types, &frame(), sinks);
    assert!(failed.is_empty());
    let mut entities: Vec<Entity> = world.iter_entities().collect();
    entities.sort_unstable();
    for (place, e) in (1..).zip(entities) {
        assert_eq!(world.get::<Mover>(e).unwrap().count, place);
    }
}

#[test]
fn a_call_that_reaches_more_than_its_entity_keeps_one_thread() {
    // Every other call answers from the run, or asks it for something, in an order.
    let own = [
        "dt",
        "action_value",
        "action_down",
        "action_pressed",
        "action_released",
        "ui_event",
        "sin",
        "cos",
        "tan",
        "asin",
        "acos",
        "atan",
        "atan2",
        "exp",
        "log",
        "pow",
        "powi",
        "sqrt",
        "abs",
        "floor",
        "ceil",
        "min",
        "max",
        "clamp",
        "text_of_int",
        "text_of_float",
        "float_of_text",
        "anim_set_float",
        "anim_set_bool",
        "anim_trigger",
    ];
    for call in CALLS {
        use atlas_lang::Type;
        use atlas_script::Param;
        let args: Vec<&str> = call
            .params
            .iter()
            .map(|p| match p.takes {
                Param::Name | Param::Value(Type::Str) => "\"debug\"",
                Param::Layers => "\"\"",
                Param::Value(Type::F64) => "1.0",
                Param::Value(Type::Bool) => "true",
                Param::Value(Type::U64) => "uint64(1)",
                Param::Value(Type::I64) => "int64(1)",
                Param::Value(_) => "1",
            })
            .collect();
        let text = format!(
            "void tick(Mover& m) {{ m.count = 1; {}({}); }}",
            call.flat,
            args.join(", ")
        );
        assert_eq!(
            load(&text).writes_only_its_entity(),
            own.contains(&call.flat) || is_line(call.flat),
            "{}",
            call.flat
        );
    }
    // A script without components runs once, and one of two entries is enough to know more.
    assert!(!load("void tick() { double a = dt(); }").writes_only_its_entity());
    let paused = "int n = 0; void tick(Mover& m) { m.count = 1; }
        void tick_paused(Mover& m) { n = 2; }";
    assert!(!load(paused).writes_only_its_entity());
    // Reading a module variable, or giving it its first value, is not writing it.
    let reads =
        "double k = 2.0; const int N = 3; void tick(Mover& m) { m.speed = k; m.count = N; }";
    assert!(load(reads).writes_only_its_entity());
}

/// Whether `call` writes a log line.
fn is_line(call: &str) -> bool {
    call.starts_with("log_") && call != "log_enabled"
}

/// A script that fails in the middle of its writes for some entities, logs before it fails and
/// asks its animation graph for something.
fn failing(more: &str) -> String {
    format!(
        "void tick(Mover& m) {{
            {more}
            m.speed += 1.0;
            anim_set_float(\"speed\", m.speed);
            if (m.count == 3) {{ log_info(\"ai\", \"three\"); }}
            m.count = 12 / (m.count - 3);
            if (m.count == 4) {{ log_warning(\"four\"); }}
        }}"
    )
}

#[test]
fn failures_and_logs_come_in_the_same_order_at_any_thread_count() {
    let one = left(&failing(ONE_THREAD), 1, 2);
    assert!(!load(&failing(ONE_THREAD)).writes_only_its_entity());
    assert!(load(&failing("")).writes_only_its_entity());
    assert!(one.failures.len() > 500 && one.lines.len() > 500 && one.anims.len() > 5000);
    let firsts: Vec<_> = one.failures.iter().map(|f| f.0).collect();
    assert!(!firsts.is_sorted(), "two ticks, each in entity order");
    for threads in [1, 4, 12] {
        let many = left(&failing(""), threads, 2);
        // Only the instruction count of the refusal differs: the script is another one.
        assert_eq!(many.failures.len(), one.failures.len());
        for (a, b) in many.failures.iter().zip(&one.failures) {
            assert_eq!(a.0, b.0);
        }
        // The order of the lines is written down for the first ones a tick keeps.
        let first = |left: &Left| left.lines[..LINES_PER_TICK].to_vec();
        assert_eq!(first(&many), first(&one), "{threads} threads");
        assert_eq!(many.lines.len(), one.lines.len(), "{threads} threads");
        assert_eq!(many.anims, one.anims, "{threads} threads");
        // What a failure leaves in the world is what it leaves on one thread.
        assert_eq!(many.digest, one.digest, "{threads} threads");
        if threads != 1 {
            assert_eq!(many, left(&failing(""), 1, 2), "{threads} threads");
        }
    }
}

#[test]
fn a_run_that_logs_without_end_keeps_the_first_lines_of_each_kind() {
    let text = "void tick(const Mover& m) {
        for (int i = 0; i < 40; i++) { log_info(\"a\"); if (i == 7) { log_error(\"b\"); } }
    }";
    let one = left(text, 1, 1);
    let entities = crowd().len();
    assert_eq!(one.lines.len(), entities * 41, "every line is given");
    let of = |left: &Left, text: &str| left.lines.iter().filter(|l| l.3 == text).count();
    assert_eq!((of(&one, "a"), of(&one, "b")), (entities * 40, entities));
    let mut expected = Vec::new();
    let mut sorted: Vec<Entity> = crowd().iter_entities().collect();
    sorted.sort_unstable();
    for e in sorted {
        for i in 0..40 {
            expected.push((Some(e), "a"));
            if i == 7 {
                expected.push((Some(e), "b"));
            }
        }
    }
    for (line, (entity, text)) in one.lines.iter().zip(&expected).take(LINES_PER_TICK) {
        assert_eq!((line.2, line.3.as_str()), (*entity, *text));
    }
    assert_eq!(left(text, 12, 1), one);
}

#[test]
fn what_entities_of_several_kinds_leave_comes_in_entity_order() {
    // Every other entity is in another archetype, so in the storage they are apart.
    let mut world = World::new();
    let mut entities = Vec::new();
    for i in 0..100 {
        let m = mover(f64::from(i), 0.0, 1);
        entities.push(if i % 2 == 0 {
            world.spawn((m,)).unwrap()
        } else {
            world.spawn((m, Tag { level: 1 })).unwrap()
        });
    }
    let text = "void tick(const Mover& m) { log_info(\"a\"); int n = 1 / (m.count - 1); }";
    let (mut system, heard) = (load(text), Heard::default());
    let sinks = EntitySinks {
        log: Some(&heard),
        ..EntitySinks::default()
    };
    let failed = system.run(&mut world, &types(), &frame());
    assert!(failed
        .iter()
        .map(|f| f.entity)
        .eq(entities.iter().copied().map(Some)));
    system.run_with_sinks(&mut world, &types(), &frame(), sinks);
    let lines = heard.lines.into_inner();
    assert!(lines.iter().map(|l| l.2).eq(entities.into_iter().map(Some)));
}

/// The change tick of the component `T` in the chunk of `e`.
fn changed<T: 'static>(world: &World, e: Entity) -> u64 {
    let id = std::any::TypeId::of::<T>();
    world.changed_tick_id(e, id).unwrap()
}

#[test]
fn an_equal_write_does_not_mark_the_chunk() {
    // One thread and by chunks: the same write.
    for more in ["", ONE_THREAD] {
        let mut world = World::new();
        let rows = (0..CHUNK_CAPACITY + 10).map(|i| (mover(0.0, f64::from(i as u32), 1),));
        let e = world.spawn_batch(rows).unwrap();
        let (first, second) = (e[0], e[CHUNK_CAPACITY]);
        let types = types();
        let run = |world: &mut World, body: &str| {
            world.advance_tick();
            let mut system = load(&format!("void tick(Mover& m) {{ {more} {body} }}"));
            let sinks = EntitySinks::default();
            let jobs = JobSystem::new(4).unwrap();
            let failed = system.run_on(&jobs, world, &types, &frame(), sinks);
            assert!(failed.is_empty(), "{failed:?}");
            let now = world.tick();
            (
                changed::<Mover>(world, first) == now,
                changed::<Mover>(world, second) == now,
            )
        };
        assert_eq!(run(&mut world, "m.count = 1;"), (false, false));
        assert_eq!(run(&mut world, "m.offset.x = m.offset.x;"), (false, false));
        assert_eq!(run(&mut world, "double a = m.speed;"), (false, false));
        let one = "if (m.offset.x == 4100.0) { m.count = 2; } else { m.count = 1; }";
        assert_eq!(run(&mut world, one), (false, true), "only its chunk");
        // Zero and minus zero are equal to a script and not to the hash of the world.
        assert_eq!(run(&mut world, "m.speed = -m.speed;"), (true, true));
        assert!(world.get::<Mover>(first).unwrap().speed.is_sign_negative());
        // A number that is none is not equal to itself, and its bits are.
        let none = "m.speed = 0.0 / (m.speed * 0.0);";
        assert_eq!(run(&mut world, none), (true, true));
        assert!(world.get::<Mover>(first).unwrap().speed.is_nan());
        assert_eq!(run(&mut world, "m.speed = m.speed;"), (false, false));
        // Only the last write of a call counts.
        let twice = "m.count = 9; m.count = 1;";
        assert_eq!(run(&mut world, twice), (false, true));
    }
}

/// Scripts of their own entity in the forms the samples use.
const FORMS: [&str; 4] = [
    "void tick(Mover& m) {
         if (m.active) { m.offset.x = -m.offset.x; m.count += 1; }
         m.active = !m.active;
     }",
    "double k = 0.75;
     double apart(double a, double b) { return a > b ? a - b : b - a; }
     void tick(Mover& m) {
         m.offset.y += sin(m.speed) * dt();
         if (apart(m.offset.y, 0.0) > 1.5) { m.offset.y = 0.0; m.speed = m.speed * k + 0.1; }
     }",
    "void tick(const Tag& t, Mover& m) {
         m.speed += 1.0 / (1.0 + double(t.level));
         if (m.count > 3) { m.count = m.count / int(t.level); }
     }",
    "void tick(Mover& m) {
         m.offset.z += action_value(\"walk\") * dt();
         if (action_down(\"jump\")) { m.offset.z += 1.0; anim_trigger(\"jump\"); }
         if (ui_event(\"go\")) { m.count = 0; }
     }",
];

#[test]
fn parallel_scripts_hash_the_same_at_1_4_and_12_threads() {
    for text in FORMS {
        let own = load(text);
        assert!(own.writes_only_its_entity(), "{text}");
        let one = left(text, 1, 6);
        for threads in [4, 12] {
            assert_eq!(left(text, threads, 6), one, "{threads} threads: {text}");
        }
        // And as the road of one thread, which goes entity by entity through the world.
        let ordered = text.replacen("Mover& m) {", &format!("Mover& m) {{ {ONE_THREAD}"), 1);
        assert!(!load(&ordered).writes_only_its_entity());
        let ordered = left(&ordered, 1, 6);
        assert_eq!(ordered.digest, one.digest, "{text}");
        assert_eq!(ordered.anims, one.anims, "{text}");
        assert_eq!(ordered.failures.len(), one.failures.len(), "{text}");
    }
}

#[test]
fn an_equal_write_by_name_does_not_mark_the_chunk() {
    let mut types = TypeRegistry::new();
    types.register_component::<Meeting>().unwrap();
    let bindings = Bindings::from_registry(&types);
    let mut world = World::new();
    let e = world.spawn((Meeting::default(),)).unwrap();
    // By chunks and on one thread.
    for more in ["", "if (m.x == -99.0) { despawn(1); }"] {
        for (body, marks) in [
            ("m.x = 1.0;", true),
            ("m.x = 1.0;", false),
            ("m.x = 0.0;", true),
        ] {
            world.advance_tick();
            let text = format!("void tick(Meeting& m) {{ {more} {body} }}");
            let mut system = ScriptSystem::load("name.as", &text, &bindings).unwrap();
            assert_eq!(system.writes_only_its_entity(), more.is_empty());
            assert!(system.run(&mut world, &types, &frame()).is_empty());
            let now = world.tick();
            assert_eq!(changed::<Meeting>(&world, e) == now, marks, "{more} {body}");
        }
    }
}

/// A number that keeps what it is given and then refuses it.
#[derive(Clone, Debug, Default)]
struct Grudge(f64);

impl Reflect for Grudge {
    fn to_value(&self) -> Data {
        self.0.to_value()
    }

    fn apply(&mut self, value: &Data) -> Result<()> {
        self.0.apply(value)?;
        Err(AtlasError::InvalidArgument("refused".to_owned()))
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

#[derive(Clone, Debug, Default)]
struct Stubborn {
    x: Grudge,
}

impl Reflect for Stubborn {
    fn to_value(&self) -> Data {
        Data::Struct(vec![("x".to_owned(), self.x.to_value())])
    }

    fn apply(&mut self, _: &Data) -> Result<()> {
        Ok(())
    }

    fn field(&self, name: &str) -> Option<&dyn Reflect> {
        (name == "x").then_some(&self.x)
    }

    fn field_mut(&mut self, name: &str) -> Option<&mut dyn Reflect> {
        (name == "x").then_some(&mut self.x)
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

impl Describe for Stubborn {
    fn type_info() -> TypeInfo {
        TypeInfo::new("Stubborn", vec![FieldInfo::new("x", "f64")])
    }
}

#[test]
fn a_refused_write_that_changed_something_marks_the_chunk() {
    let mut types = TypeRegistry::new();
    types.register_component::<Stubborn>().unwrap();
    let bindings = Bindings::from_registry(&types);
    // By chunks and on one thread.
    for more in ["", "if (s.x == -99.0) { despawn(1); }"] {
        let mut world = World::new();
        let e = world.spawn((Stubborn::default(),)).unwrap();
        world.advance_tick();
        let text = format!("void tick(Stubborn& s) {{ {more} s.x = 1.0; }}");
        let mut system = ScriptSystem::load("refused.as", &text, &bindings).unwrap();
        assert_eq!(system.writes_only_its_entity(), more.is_empty());
        assert_eq!(system.run(&mut world, &types, &frame()).len(), 1);
        assert_eq!(world.get::<Stubborn>(e).unwrap().x.0, 1.0);
        assert_eq!(changed::<Stubborn>(&world, e), world.tick(), "{more}");
    }
}

/// The behaviour `own` with nothing set for its fields.
fn carrying() -> Behaviours {
    let mut carried = Behaviours::default();
    carried.carry("own", Vec::new());
    carried
}

fn behaviour(text: &str, types: &TypeRegistry) -> ScriptSystem {
    ScriptSystem::load("own.as", text, &Bindings::from_registry(types)).unwrap()
}

/// By chunks and on one thread, the fields of an entity change with a call that ends well, and the
/// chunk is marked then and only then.
#[test]
fn a_field_changes_and_marks_with_a_call_that_ends_well() {
    let mut types = types();
    types.register_component::<Stubborn>().unwrap();
    let value = |world: &World, e| world.get::<Behaviours>(e).unwrap().value("own", "n");
    for more in ["", "if (n == -99) { despawn(1); }"] {
        let fields = "[export] int n = 0;\n[behaviour] void tick";
        let mut world = World::new();
        let e = world.spawn((mover(0.0, 0.0, 0), carrying())).unwrap();
        let text = format!("{fields}(const Mover& m) {{ {more} n += m.count; }}");
        let mut system = behaviour(&text, &types);
        assert_eq!(system.writes_only_its_entity(), more.is_empty());
        for (count, sum) in [(0, 0), (0, 0), (2, 2), (0, 2)] {
            world.get_mut::<Mover>(e).unwrap().count = count;
            world.advance_tick();
            let first = value(&world, e).is_none();
            assert!(system.run(&mut world, &types, &frame()).is_empty());
            assert_eq!(value(&world, e), Some(Data::Int(sum)), "{more}");
            // The first call gives the entity its defaults.
            let marked = changed::<Behaviours>(&world, e) == world.tick();
            assert_eq!(marked, first || count > 0, "{more} {count}");
        }
        // The call itself ends well; what it wrote is refused after it.
        let mut world = World::new();
        let e = world.spawn((Stubborn::default(), carrying())).unwrap();
        let text = format!("{fields}(Stubborn& s) {{ {more} n += 1; s.x = 1.0; }}");
        let mut system = behaviour(&text, &types);
        assert_eq!(system.run(&mut world, &types, &frame()).len(), 1);
        assert_eq!(value(&world, e), Some(Data::Int(0)), "{more}");
    }
}

#[test]
fn a_variable_that_is_not_exported_stays_one_for_all_carriers() {
    let text = "int seen = 0;\n[export] int n = 0;\n\
                [behaviour] void tick(const Mover& m) { seen += 1; n = seen; }";
    let mut system = behaviour(text, &types());
    assert!(!system.writes_only_its_entity());
    let mut world = World::new();
    let rows = (0..3).map(|_| (mover(0.0, 0.0, 0), carrying()));
    let entities = world.spawn_batch(rows).unwrap();
    assert!(system.run(&mut world, &types(), &frame()).is_empty());
    for (e, n) in entities.into_iter().zip(1..) {
        let carried = world.get::<Behaviours>(e).unwrap();
        assert_eq!(carried.value("own", "n"), Some(Data::Int(n)));
    }
}

#[test]
fn value_types_give_the_same_hash_at_1_and_n_threads() {
    let body = "Vec3 v = m.offset; v += Vec3(m.speed, sin(m.speed), -0.25) * dt();
        if (v == m.offset) { v = -v; }
        m.offset = m.count > 3 ? v / 3 : Vec3(v.y, v.z, v.x) + PUSH;
        Color c = Color(1, 0.5f, 0, 1) * float(m.speed);
        m.speed = c.r - c.g;";
    let text = |more: &str| {
        format!("const Vec3 PUSH = Vec3(0.1, 0, 1);\nvoid tick(Mover& m) {{ {more} {body} }}")
    };
    assert!(load(&text("")).writes_only_its_entity());
    let one = left(&text(""), 1, 3);
    assert!(one.failures.is_empty());
    assert_ne!(one.digest, digest(&crowd(), &types()));
    for threads in [2, 5, 8] {
        assert_eq!(left(&text(""), threads, 3), one, "{threads} threads");
    }
    assert_eq!(left(&text(ONE_THREAD), 4, 3), one, "entity after entity");
}
