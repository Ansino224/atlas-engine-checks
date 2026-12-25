//! The maths of a script (`sin` to `clamp` and `**`): the deterministic functions of
//! `atlas-math`, so a script gives the same bits on every machine and thread count; and the
//! modules in deterministic mode, which refuse a call that is not (ASL-4).

use atlas_ecs::{Entity, JobSystem, World, CHUNK_CAPACITY};
use atlas_lang::Type;
use atlas_math::det;
use atlas_script::{Bindings, EntitySinks, Frame, Param, Permissions, CALLS};
use atlas_script_as::ScriptSystem;

use super::{at_rest, get, load, load_error, mover, run, types, Mover};

#[test]
fn script_sin_and_cos_are_the_deterministic_ones() {
    let mut world = World::new();
    let angles = [0.0, 0.5, -1.25, std::f64::consts::FRAC_PI_2, 3.0, 1.0e6];
    let entities: Vec<_> = angles
        .iter()
        .map(|&a| world.spawn((mover(a, 0.0, 0),)).unwrap())
        .collect();
    let mut system = load(
        "void tick(Mover& m) {
            m.offset.x = sin(m.speed);
            m.offset.y = cos(m.speed);
            m.offset.z = sin(1) + cos(2);
        }",
    );
    assert!(run(&mut system, &mut world).is_empty());
    for (entity, angle) in entities.into_iter().zip(angles) {
        let m = get(&world, entity);
        assert_eq!(
            m.offset.x.to_bits(),
            det::sin(angle).to_bits(),
            "sin {angle}"
        );
        assert_eq!(
            m.offset.y.to_bits(),
            det::cos(angle).to_bits(),
            "cos {angle}"
        );
        assert_eq!(
            m.offset.z.to_bits(),
            (det::sin(1.0) + det::cos(2.0)).to_bits(),
            "a whole number is converted"
        );
    }
    // One number each: no other count loads.
    for text in [
        "void tick(Mover& m) { m.offset.x = sin(); }",
        "void tick(Mover& m) { m.offset.x = cos(1.0, 2.0); }",
    ] {
        let error = load_error(text);
        assert!(error.code().to_string().starts_with("ATL-"), "{error}");
    }
}

/// Numbers where a maths function changes what it does: zeros of both signs, both infinities,
/// the ends of the range, whole numbers, halves, and a `NaN` as two processors make it.
const NUMBERS: [f64; 26] = [
    0.0,
    -0.0,
    0.3,
    -0.5,
    0.5,
    1.0,
    -1.0,
    1.5,
    -1.5,
    2.0,
    -2.5,
    3.0,
    100.25,
    -1.0e6,
    4_503_599_627_370_497.5,
    9_007_199_254_740_993.0,
    1.0e19,
    -1.0e19,
    1.0e300,
    f64::MIN_POSITIVE,
    -5.0e-324,
    f64::MAX,
    f64::INFINITY,
    f64::NEG_INFINITY,
    f64::from_bits(0x7ff8_0000_0000_0000),
    f64::from_bits(0xfff8_0000_0000_0001),
];

/// The bits of a result: the same as those of the function, and one `NaN` for all.
fn bits(x: f64) -> u64 {
    if x.is_nan() {
        0x7ff8_0000_0000_0000
    } else {
        x.to_bits()
    }
}

/// What `text` gives in `m.offset.z` for the pairs of [`NUMBERS`] in `m.offset.x` and `.y`.
fn table(expression: &str) -> Vec<(f64, f64, u64)> {
    let mut system = load(&format!(
        "void tick(Mover& m) {{
            double x = m.offset.x; double y = m.offset.y; int n = m.count;
            m.offset.z = {expression};
        }}"
    ));
    assert!(system.writes_only_its_entity(), "{expression}");
    let mut world = World::new();
    let mut entities = Vec::new();
    for x in NUMBERS {
        for y in NUMBERS {
            let mut m = mover(0.0, x, 0);
            m.offset.y = y;
            m.count = y as i32;
            entities.push((x, y, world.spawn((m,)).unwrap()));
        }
    }
    assert!(run(&mut system, &mut world).is_empty(), "{expression}");
    let result = |e| get(&world, e).offset.z.to_bits();
    entities
        .iter()
        .map(|&(x, y, e)| (x, y, result(e)))
        .collect()
}

/// `expression` gives the bits of `of` for every pair of [`NUMBERS`].
fn gives(expression: &str, of: impl Fn(f64, f64) -> f64) {
    for (x, y, found) in table(expression) {
        let wanted = of(x, y);
        assert_eq!(
            found,
            bits(wanted),
            "{expression} of {x:e} and {y:e}: {wanted:e}"
        );
    }
}

#[test]
fn script_maths_calls_are_the_det_ones() {
    gives("sin(x)", |x, _| det::sin(x));
    gives("cos(x)", |x, _| det::cos(x));
    gives("tan(x)", |x, _| det::tan(x));
    gives("asin(x)", |x, _| det::asin(x));
    gives("acos(x)", |x, _| det::acos(x));
    gives("atan(x)", |x, _| det::atan(x));
    gives("atan2(x, y)", det::atan2);
    gives("exp(x)", |x, _| det::exp(x));
    gives("log(x)", |x, _| det::ln(x));
    gives("pow(x, y)", det::powf);
    gives("powi(x, n)", |x, y| det::powi(x, y as i32));
    gives("sqrt(x)", |x, _| x.sqrt());
    gives("abs(x)", |x, _| x.abs());
    gives("floor(x)", |x, _| x.floor());
    gives("ceil(x)", |x, _| x.ceil());
}

#[test]
fn pow_operator_on_floats_uses_det_powf() {
    gives("x ** y", det::powf);
    gives("2 ** y", |_, y| det::powf(2.0, y));
    // Assigned in place, and with a float on one side only.
    let mut world = World::new();
    let e = world.spawn((mover(1.7, 0.0, 0),)).unwrap();
    let text = "void tick(Mover& m) {
        float f = 1.5f;
        m.offset.x = m.speed; m.offset.x **= 0.3;
        m.offset.y = f ** 0.3f;
        m.offset.z = f ** 0.3;
    }";
    assert!(run(&mut load(text), &mut world).is_empty());
    let m = get(&world, e);
    assert_eq!(m.offset.x.to_bits(), det::powf(1.7, 0.3).to_bits());
    let narrow = det::powf(1.5, f64::from(0.3_f32)) as f32;
    assert_eq!(m.offset.y.to_bits(), f64::from(narrow).to_bits(), "a float");
    assert_eq!(m.offset.z.to_bits(), det::powf(1.5, 0.3).to_bits());
}

#[test]
fn pow_operator_with_an_integer_exponent_uses_det_powi() {
    gives("x ** n", |x, y| det::powi(x, y as i32));
    gives("x ** 3", |x, _| det::powi(x, 3));
    gives("x ** -2", |x, _| det::powi(x, -2));
    // The two differ in the last bits, so this is not `powf` by another name.
    let (base, n) = (1.1, 17);
    assert_ne!(det::powi(base, n), det::powf(base, f64::from(n)));
    let mut world = World::new();
    let e = world.spawn((mover(base, 0.0, n),)).unwrap();
    let text = "void tick(Mover& m) {
        float f = 1.1f;
        m.offset.x = m.speed ** m.count;
        m.offset.y = f ** m.count;
        m.offset.z = m.speed ** int64(17);
        m.count = 3 ** 4;
    }";
    assert!(run(&mut load(text), &mut world).is_empty());
    let m = get(&world, e);
    assert_eq!(m.offset.x.to_bits(), det::powi(base, n).to_bits());
    let narrow = det::powi(f64::from(1.1_f32), n) as f32;
    assert_eq!(m.offset.y.to_bits(), f64::from(narrow).to_bits(), "a float");
    // An exponent `powi` cannot hold is a number like any other.
    assert_eq!(m.offset.z.to_bits(), det::powf(base, 17.0).to_bits());
    assert_eq!(m.count, 81, "between integers it stays an integer");
}

#[test]
fn a_power_is_no_call_so_a_module_variable_may_start_with_one() {
    let mut world = World::new();
    let e = world.spawn((mover(0.0, 0.0, 0),)).unwrap();
    let text = "double start = 1.1 ** 17; void tick(Mover& m) { m.speed = start; }";
    assert!(run(&mut load(text), &mut world).is_empty());
    let speed = get(&world, e).speed;
    assert_eq!(speed.to_bits(), det::powi(1.1, 17).to_bits());
}

/// The written rule: a `NaN` gives `NaN`, -0 is below 0, and the high end of `clamp` wins.
#[test]
fn min_max_and_clamp_have_one_rule() {
    fn low(a: f64, b: f64) -> f64 {
        match a.partial_cmp(&b) {
            None => f64::NAN,
            Some(std::cmp::Ordering::Equal) => f64::from_bits(a.to_bits() | b.to_bits()),
            Some(std::cmp::Ordering::Less) => a,
            Some(std::cmp::Ordering::Greater) => b,
        }
    }
    let high = |a: f64, b: f64| -low(-a, -b);
    gives("min(x, y)", low);
    gives("max(x, y)", high);
    gives("clamp(x, y, 1.0)", |x, y| low(high(x, y), 1.0));
    gives("clamp(x, 1, y)", |x, y| low(high(x, 1.0), y));
    gives("clamp(1, x, y)", |x, y| low(high(1.0, x), y));
    // By hand, so the rule does not rest on the functions of this test.
    let one = |call: &str| table(call)[0].2;
    assert_eq!(one("min(0.0, -0.0)"), (-0.0_f64).to_bits());
    assert_eq!(one("min(-0.0, 0.0)"), (-0.0_f64).to_bits());
    assert_eq!(one("max(0.0, -0.0)"), 0.0_f64.to_bits());
    assert_eq!(one("max(-0.0, 0.0)"), 0.0_f64.to_bits());
    assert_eq!(one("clamp(-0.0, 0.0, 1.0)"), 0.0_f64.to_bits());
    assert_eq!(one("clamp(5.0, 8.0, 2.0)"), 2.0_f64.to_bits());
    assert_eq!(one("clamp(0.0, 8.0, 2.0)"), 2.0_f64.to_bits());
    let nan = 0x7ff8_0000_0000_0000;
    for call in [
        "min(1.0, 0.0 / 0.0)",
        "max(0.0 / 0.0, 1.0)",
        "clamp(1.0, 0.0, 0.0 / 0.0)",
    ] {
        assert_eq!(one(call), nan, "{call}");
    }
}

#[test]
fn integers_stay_integers_in_abs_min_max_and_clamp() {
    let mut world = World::new();
    let e = world.spawn((mover(0.0, 0.0, -7),)).unwrap();
    let mut gives = |body: &str, count: i32| {
        world.get_mut::<Mover>(e).unwrap().count = -7;
        let mut system = load(&format!("void tick(Mover& m) {{ {body} }}"));
        assert!(run(&mut system, &mut world).is_empty(), "{body}");
        assert_eq!(get(&world, e).count, count, "{body}");
    };
    gives("m.count = abs(m.count);", 7);
    gives("m.count = min(m.count, 3);", -7);
    gives("m.count = max(m.count, 3);", 3);
    gives("m.count = clamp(m.count, -2, 9);", -2);
    gives("m.count = clamp(5, 8, 2);", 2);
    // The smallest integer has no positive form: it stays, as `-x` leaves it.
    gives("m.count = abs(-2147483647 - 1);", i32::MIN);
    gives(
        "m.count = abs(int64(-9223372036854775807) - 1) < 0 ? 1 : 0;",
        1,
    );
    // An integer of 64 bits keeps every digit, also beside a narrower one: a double would not,
    // and it does not become an `int64` by itself.
    let mut keeps = |call: &str, wanted: &str| {
        let body = format!("int64 big = 9007199254740993; int64 r = {call}; int64 w = {wanted};");
        gives(&format!("{body} m.count = r == w ? 1 : 0;"), 1);
    };
    keeps("max(big, m.count)", "big");
    keeps("min(-big, 1)", "-big");
    keeps("clamp(big, 0, big)", "big");
    keeps("abs(-big)", "big");
    // An integer without a sign has no form of its own: it widens.
    gives(
        "uint u = 4000000000; int64 r = max(u, 1); m.count = r == 4000000000 ? 1 : 0;",
        1,
    );
    gives("uint64 u = 3; double d = max(u, 1); m.count = int(d);", 3);
    // Both forms in one script, and one number that is not whole is enough for the other form.
    gives(
        "double d = min(m.count, 0.5); m.count = min(m.count, 0) + int(d);",
        -14,
    );
    let error = load_error("void tick(Mover& m) { m.count = min(m.count, 0.5); }");
    assert_eq!(error.code().to_string(), "ATL-LANG-0011", "{error}");
    let error = load_error("void tick(Mover& m) { m.speed = min(true, 0.5); }");
    assert_eq!(error.code().to_string(), "ATL-LANG-0011", "{error}");
}

#[test]
fn a_name_the_script_declares_is_its_own() {
    let mut world = World::new();
    let e = world.spawn((mover(2.0, 0.0, 0),)).unwrap();
    let text = "double max = 4.0;
        double min(double a) { return a + 10.0; }
        int clamp(int a, int b, int c) { return a * 100 + b * 10 + c; }
        void tick(Mover& m) {
            double exp = 0.5; double log = exp + max;
            m.offset.x = min(m.speed);
            m.offset.y = log;
            m.count = clamp(1, 2, 3);
        }";
    assert!(run(&mut load(text), &mut world).is_empty());
    let m = get(&world, e);
    assert_eq!((m.offset.x, m.offset.y, m.count), (12.0, 4.5, 123));
}

#[test]
fn non_det_native_in_a_deterministic_module_is_atl_scr_0031() {
    let bindings = Bindings::from_registry(&types());
    let strict = bindings
        .clone()
        .with_permissions(Permissions::PROJECT.deterministic());
    let load = |call: &str, bindings: &Bindings| {
        let text = format!("void tick(Mover& m) {{\n    {call};\n}}");
        ScriptSystem::load("test.as", &text, bindings)
    };
    let mut refused = std::collections::BTreeSet::new();
    for row in CALLS {
        let args: Vec<&str> = row
            .params
            .iter()
            .map(|arg| match arg.takes {
                Param::Name | Param::Value(Type::Str) => "\"debug\"",
                Param::Layers => "\"\"",
                Param::Value(Type::Bool) => "true",
                Param::Value(Type::U64) => "uint64(1)",
                Param::Value(_) => "1",
            })
            .collect();
        let call = format!("{}({})", row.flat, args.join(", "));
        assert!(load(&call, &bindings).is_ok(), "{call}: any module may");
        match load(&call, &strict) {
            Ok(_) => assert!(row.deterministic(), "{call}"),
            Err(error) => {
                assert!(!row.deterministic(), "{call}: {error}");
                assert_eq!(error.code().to_string(), "ATL-SCR-0031", "{error}");
                let text = error.to_string();
                assert!(
                    text.contains(row.flat) && text.contains("test.as"),
                    "{text}"
                );
                let span = error.to_diagnostic().span.unwrap();
                assert_eq!(span.start, 26 + row.flat.len(), "it names the place");
                refused.insert(row.flat);
            }
        }
    }
    // What the machine or the person says, and not the world, its input or a recorded answer.
    let machine = [
        "log_enabled",
        "pointer_held",
        "pointer_hold",
        "setting_is",
        "setting_number",
        "setting_set_number",
        "setting_set_text",
    ];
    assert_eq!(refused.into_iter().collect::<Vec<_>>(), machine);
}

#[test]
fn maths_results_equal_at_1_and_n_threads() {
    let text = "double turn(double a) { return sin(a) * tan(a / 3.0) + atan2(a, 2.0); }
        void tick(Mover& m) {
            double x = m.speed;
            m.offset.x = turn(x) + exp(-abs(x) / 50.0) + log(1.0 + x * x);
            m.offset.y = pow(abs(x) + 0.1, 0.37) + 1.0001 ** m.count + sqrt(x);
            m.offset.z = clamp(asin(x / 500.0) + acos(x / 900.0), min(x, 0.2), max(x, 0.4));
            m.speed = floor(x) + ceil(x / 3.0) ** 0.5;
            m.count = max(m.count, 40) % 97;
        }";
    let types = types();
    let left = |threads: usize| {
        let jobs = JobSystem::new(threads).unwrap();
        let mut system = load(text);
        assert!(system.writes_only_its_entity(), "it is shared out");
        let mut world = World::new();
        let count = i32::try_from(3 * CHUNK_CAPACITY).unwrap();
        let entities: Vec<Entity> = (0..count)
            .map(|i| {
                world
                    .spawn((mover(f64::from(i) * 0.17 - 200.0, 0.0, i),))
                    .unwrap()
            })
            .collect();
        let frame = Frame {
            dt: 0.5,
            actions: &at_rest,
            screens: None,
            sounds: None,
            saves: None,
        };
        for _ in 0..3 {
            let sinks = EntitySinks::default();
            let failed = system.run_on(&jobs, &mut world, &types, &frame, sinks);
            assert!(failed.is_empty(), "{failed:?}");
        }
        let bits = |e: &Entity| {
            let m = get(&world, *e);
            let numbers = [m.offset.x, m.offset.y, m.offset.z, m.speed];
            (numbers.map(f64::to_bits), m.count)
        };
        entities.iter().map(bits).collect::<Vec<_>>()
    };
    let one = left(1);
    for threads in [2, 4, 8] {
        assert_eq!(left(threads), one, "{threads} threads");
    }
}
