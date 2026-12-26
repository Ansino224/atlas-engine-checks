//! Random programs (grammar page, section 11): the same world and the same failures by columns, one
//! entity after the other, and on any number of threads.

use atlas_ecs::{Entity, World};

use super::common::XorShift;
use super::world::{load, tick_on, Mover, Stunned};

/// Writes a random program whose every value has a type.
struct Writer {
    rng: XorShift,
    /// The `var` names of each kind in reach.
    ints: Vec<String>,
    floats: Vec<String>,
    names: usize,
    text: String,
}

impl Writer {
    fn one<'a>(&mut self, of: &[&'a str]) -> &'a str {
        of[self.rng.below(of.len())]
    }

    fn name(&mut self, of: fn(&Self) -> &Vec<String>, other: &[&str]) -> String {
        let count = of(self).len() + other.len();
        let at = self.rng.below(count);
        match other.get(at) {
            Some(name) => (*name).to_owned(),
            None => of(self)[at - other.len()].clone(),
        }
    }

    fn int(&mut self, deep: usize) -> String {
        if deep == 0 || self.rng.below(4) == 0 {
            let small = (i64::try_from(self.rng.below(9)).unwrap() - 2).to_string();
            return self.name(|w| &w.ints, &["m.count", "m.small", &small]);
        }
        let (a, b) = (self.int(deep - 1), self.int(deep - 1));
        match self.rng.below(8) {
            0..=2 => format!("({a} {} {b})", self.one(&["+", "-", "*"])),
            3 => format!("({a} {} {b})", self.one(&["//", "%"])),
            4 => format!("(if {} then {a} else {b})", self.truth(deep - 1)),
            5 => format!("{}({a}, {b})", self.one(&["min", "max", "mix"])),
            6 => {
                let word = self.one(&["round", "floor", "ceil", "int"]);
                format!("{word}(clamp({}, -99, 99))", self.float(deep - 1))
            }
            _ => format!("(({a}).bit_xor({b}) % 1_000)"),
        }
    }

    fn float(&mut self, deep: usize) -> String {
        if deep == 0 || self.rng.below(4) == 0 {
            return self.name(
                |w| &w.floats,
                &["m.speed", "m.at", "m.short", "0.3", "dt.seconds"],
            );
        }
        let (a, b) = (self.float(deep - 1), self.float(deep - 1));
        match self.rng.below(6) {
            0..=2 => format!("({a} {} {b})", self.one(&["+", "-", "*", "/"])),
            3 => format!("({a} + {})", self.int(deep - 1)),
            4 => format!("sqrt({a} * {a})"),
            _ => format!("(if {} then {a} else {b})", self.truth(deep - 1)),
        }
    }

    fn truth(&mut self, deep: usize) -> String {
        let sign = self.one(&["<", "<=", ">", ">=", "==", "!="]);
        match self.rng.below(5) {
            0 if deep > 0 => {
                let (a, b) = (self.truth(deep - 1), self.truth(deep - 1));
                format!("({a} {} {b})", self.one(&["and", "or"]))
            }
            1 if deep > 0 => format!("(not {})", self.truth(deep - 1)),
            2 => "m.on".to_owned(),
            3 => format!("({} {sign} {})", self.float(deep / 2), self.float(deep / 2)),
            _ => format!("({} {sign} {})", self.int(deep / 2), self.int(deep / 2)),
        }
    }

    fn lines(&mut self, level: usize, count: usize) {
        let kept = (self.ints.len(), self.floats.len());
        for _ in 0..count {
            let line = match self.rng.below(9) {
                0 => {
                    let value = self.int(3);
                    let name = self.new_name();
                    self.ints.push(name.clone());
                    format!("var {name} = {value}")
                }
                1 => {
                    let value = self.float(3);
                    let name = self.new_name();
                    self.floats.push(name.clone());
                    format!("var {name} = {value}")
                }
                2 => format!("m.at = {}", self.float(3)),
                3 => format!("m.count = ({}) % 10_007", self.int(3)),
                4 => format!("m.small = clamp({}, -50, 50)", self.int(2)),
                5 => format!("m.on = {}", self.truth(2)),
                6 if !self.ints.is_empty() => {
                    let name = self.name(|w| &w.ints, &[]);
                    format!("{name} {} {}", self.one(&["=", "+=", "-="]), self.int(2))
                }
                7 if level < 4 => {
                    let truth = self.truth(2);
                    self.open(level, &format!("if {truth}:"));
                    self.lines(level + 1, 2);
                    self.open(level, "else:");
                    self.lines(level + 1, 1);
                    continue;
                }
                _ if level < 4 => {
                    let (name, end) = (self.new_name(), self.rng.below(6));
                    self.open(level, &format!("for {name} in range({end}):"));
                    self.lines(level + 1, 2);
                    let truth = self.truth(1);
                    self.open(level + 1, &format!("if {truth}:"));
                    let leave = self.one(&["stop", "skip"]);
                    self.open(level + 2, leave);
                    continue;
                }
                _ => "pass".to_owned(),
            };
            self.open(level, &line);
        }
        self.ints.truncate(kept.0);
        self.floats.truncate(kept.1);
    }

    fn new_name(&mut self) -> String {
        self.names += 1;
        format!("v{}", self.names)
    }

    fn open(&mut self, level: usize, line: &str) {
        self.text.push_str(&"    ".repeat(level));
        self.text.push_str(line);
        self.text.push('\n');
    }
}

fn program(seed: u64) -> String {
    let mut writer = Writer {
        rng: XorShift(seed),
        ints: Vec::new(),
        floats: Vec::new(),
        names: 0,
        text: "func mix(a: int, b: int) -> int:\n    return (a - b) % 97\n".to_owned(),
    };
    let lines = 3 + writer.rng.below(6);
    writer.open(0, "system one(var m: Mover, without Stunned):");
    writer.lines(1, lines);
    writer.open(0, "system two(var m: Mover, s: Stunned):");
    writer.lines(1, 3);
    writer.text
}

/// What three ticks leave: every mover, and the failures with their entity.
fn left(text: &str, threads: usize) -> (Vec<String>, Vec<(Option<Entity>, String)>) {
    let mut script = load(text);
    let mut world = World::new();
    let mut entities = Vec::new();
    for i in 0..600_i64 {
        let mover = Mover {
            speed: i as f64 / 9.0 - 20.0,
            at: (i % 13) as f64 * 0.7,
            count: i - 300,
            small: (i % 7) as i32,
            short: i as f32 * 0.1,
            on: i % 3 == 0,
            ..Mover::default()
        };
        entities.push(if i % 4 == 0 {
            world.spawn((mover, Stunned::default())).unwrap()
        } else {
            world.spawn((mover,)).unwrap()
        });
    }
    let mut failed = Vec::new();
    for _ in 0..3 {
        failed.extend(tick_on(&mut script, &mut world, threads));
    }
    let bits = |e: &Entity| {
        let m = world.get::<Mover>(*e).unwrap();
        // The text of a number is the shortest that reads back, so it says the bits.
        format!("{m:?}")
    };
    (entities.iter().map(bits).collect(), failed)
}

#[test]
fn a_random_program_leaves_the_same_world_on_every_road() {
    let (mut ran, mut stopped) = (0, 0);
    for seed in 1..=120_u64 {
        let text = program(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        // A line more, which writes what the entities share, keeps the script on one thread.
        let alone = format!("shared var calls = 0\n{text}    calls += 1\n")
            .replace("without Stunned):\n", "without Stunned):\n    calls += 1\n");
        assert!(load(&text).writes_only_its_entity(), "{text}");
        assert!(!load(&alone).writes_only_its_entity(), "{alone}");
        let by_columns = left(&text, 1);
        for threads in [2, 4, 8] {
            assert!(left(&text, threads) == by_columns, "{threads}: {text}");
        }
        let one_by_one = left(&alone, 1);
        assert_eq!(one_by_one.0, by_columns.0, "{text}");
        let entities = |failed: &[(Option<Entity>, String)]| -> Vec<_> {
            failed.iter().map(|(entity, _)| *entity).collect()
        };
        assert_eq!(entities(&one_by_one.1), entities(&by_columns.1), "{text}");
        stopped += by_columns.1.len();
        ran += by_columns.0.len() * 3;
    }
    assert!(stopped > 0 && stopped < ran / 2, "{stopped} of {ran}");
}
