//! Field access resolved at link time (audit 2026-11-28 O8): each component field a script
//! reads or writes is one entry found when the script loads, writes wait in a small list by
//! that entry, and one machine runs every entity of a tick. A property test checks the results
//! against the same arithmetic done in Rust.

use proptest::prelude::*;

use super::{get, load, mover, run, Mover, Tag};
use atlas_ecs::World;
use atlas_reflect::Value;

#[test]
fn field_accessor_resolved_at_link() {
    let system = load(
        "void tick(const Tag& t, Mover& m) {
            m.offset.x += m.speed;
            m.offset.x += 1.0;
            m.count = int(t.level) + m.count;
        }",
    );
    // One entry per field, whatever the number of calls: parameter order, then path order.
    assert_eq!(
        system.fields(),
        [
            ("Tag", "level"),
            ("Mover", "count"),
            ("Mover", "offset.x"),
            ("Mover", "speed"),
        ]
    );
    let mut world = World::new();
    let e = world.spawn((mover(2.0, 1.0, 5), Tag { level: 3 })).unwrap();
    let mut system = system;
    assert!(run(&mut system, &mut world).is_empty());
    let m = get(&world, e);
    assert_eq!((m.offset.x, m.count), (4.0, 8));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    /// Over any entities and ticks, a script that reads back what it wrote in the same call
    /// gives what the same steps give in Rust, entity by entity.
    #[test]
    fn pending_writes_and_one_machine_match_the_plain_arithmetic(
        counts in prop::collection::vec(-20_i32..20, 1..6),
        ticks in 1_usize..4,
    ) {
        let mut system = load(
            "void tick(Mover& m) {
                m.count += 3;
                m.count = m.count * 2;
                if (m.count > 10) { m.speed = m.speed + 1.0; }
            }",
        );
        let mut world = World::new();
        let entities: Vec<_> = counts
            .iter()
            .map(|&c| world.spawn((mover(0.0, 0.0, c),)).unwrap())
            .collect();
        for _ in 0..ticks {
            prop_assert!(run(&mut system, &mut world).is_empty());
        }
        for (&start, &e) in counts.iter().zip(&entities) {
            let (mut count, mut speed) = (start, 0.0_f64);
            for _ in 0..ticks {
                count = (count + 3) * 2;
                if count > 10 {
                    speed += 1.0;
                }
            }
            let m: Mover = get(&world, e);
            prop_assert_eq!((m.count, m.speed), (count, speed));
        }
    }
}

// ---- Exported fields (IN-1 of inspector-scripts): `[export]` module variables become the
// per-entity fields of a `[behaviour]` script, read by the analyser, never by running it.

/// The sample of inspector-scripts section 4.1, on the test component `Mover`.
const BEHAVIOUR: &str = "/// Metres per second.
[export, range(0, 20), step(0.1), unit(\"m/s\"), group(\"Movement\")]
float speed = 2.0f;

/// How many jumps before landing.
[export, range(1, 3)]
int jumps = 2;

[export, advanced]
bool debug_draw = false;

int frames = 0;               // shared by every entity; debug view only

[behaviour]
void tick(Mover& t) {
    t.offset.z += speed * dt();
}
";

/// The codes of a file compiled without bindings, in source order.
fn codes_of(text: &str) -> Vec<String> {
    atlas_script_as::compile("test.as", text)
        .diagnostics
        .iter()
        .map(|d| d.code.to_string())
        .collect()
}

/// The one diagnostic of a file, its code, message and the text its span covers.
fn only_diagnostic(text: &str) -> (String, String, String) {
    let compiled = atlas_script_as::compile("test.as", text);
    assert_eq!(compiled.diagnostics.len(), 1, "{:?}", compiled.diagnostics);
    let d = &compiled.diagnostics[0];
    let span = d.span.as_ref().unwrap();
    (
        d.code.to_string(),
        d.message.clone(),
        text[span.start..span.end].to_owned(),
    )
}

#[test]
fn export_lists_fields_in_declaration_order() {
    let compiled = atlas_script_as::compile_with(
        "scripts/Mover.as",
        BEHAVIOUR,
        &atlas_script::Bindings::from_registry(&super::types()),
    );
    assert!(
        compiled.diagnostics.is_empty(),
        "{:?}",
        compiled.diagnostics
    );
    assert!(compiled.behaviour);
    let rows: Vec<(&str, &str, Option<atlas_reflect::Value>)> = compiled
        .fields
        .iter()
        .map(|f| (f.name.as_str(), f.type_name.as_str(), f.default.clone()))
        .collect();
    assert_eq!(
        rows,
        [
            ("speed", "f32", Some(atlas_reflect::Value::Float(2.0))),
            ("jumps", "i32", Some(atlas_reflect::Value::Int(2))),
            (
                "debug_draw",
                "bool",
                Some(atlas_reflect::Value::Bool(false))
            ),
        ],
        "`frames` is not exported"
    );
    // The loaded system keeps the same list.
    let system = load(BEHAVIOUR);
    assert!(system.is_behaviour());
    assert_eq!(system.exported(), compiled.fields);
    // A script without the marker is a system with no fields.
    let plain = atlas_script_as::compile("test.as", "int frames = 0;\nvoid tick() {}");
    assert!(!plain.behaviour && plain.fields.is_empty());
    assert!(!load("void tick(Mover& m) { m.count += 1; }").is_behaviour());
}

#[test]
fn export_reads_range_step_unit_group() {
    let compiled = atlas_script_as::compile(
        "test.as",
        "[export, range(-1.5, 20), step(0.1), unit(\"m/s\"), group(\"Movement\")]
        double speed = -0.5;
        [export, range(1, 3)] uint jumps = 2;
        [export, group(\"Debug\"), hidden, was(\"show\"), was(\"debug\")] bool draw = true;
        [export, group(\"\")] int64 seed = -7;
        [export] float plain;
        [behaviour] void tick() {}",
    );
    assert!(
        compiled.diagnostics.is_empty(),
        "{:?}",
        compiled.diagnostics
    );
    let f = &compiled.fields;
    assert_eq!(f.len(), 5);
    assert_eq!(
        f[0].range,
        Some(atlas_reflect::FieldRange {
            min: -1.5,
            max: 20.0
        })
    );
    assert_eq!(f[0].step, Some(0.1));
    assert_eq!(f[0].unit.as_deref(), Some("m/s"));
    assert_eq!(f[0].default, Some(atlas_reflect::Value::Float(-0.5)));
    assert!(!f[0].hidden && !f[0].advanced);
    // A group runs on to the next one; an empty group ends it.
    let groups: Vec<Option<&str>> = f.iter().map(|f| f.group.as_deref()).collect();
    assert_eq!(
        groups,
        [
            Some("Movement"),
            Some("Movement"),
            Some("Debug"),
            None,
            None
        ]
    );
    assert_eq!(
        (f[1].type_name.as_str(), f[1].step, f[1].unit.as_deref()),
        ("u32", None, None)
    );
    assert_eq!(f[1].default, Some(atlas_reflect::Value::UInt(2)));
    assert!(f[2].hidden);
    assert_eq!(f[2].was, ["show", "debug"]);
    assert_eq!(f[3].default, Some(atlas_reflect::Value::Int(-7)));
    // No initialiser: the value the variable starts with.
    assert_eq!(f[4].default, Some(atlas_reflect::Value::Float(0.0)));
    // An integer literal is a whole default of a real field; a `float` default is the
    // shortest decimal of its 32-bit value (what the script holds, as written), a `double`
    // default the exact 64-bit value.
    let real = atlas_script_as::compile(
        "t.as",
        "[export] float a = 3;\n[export] float b = 2.1f;\n[export] double c = 2.1f;\n\
         [export] double d = 2.1;\n[behaviour] void tick() {}",
    );
    assert!(real.diagnostics.is_empty(), "{:?}", real.diagnostics);
    let defaults: Vec<Option<atlas_reflect::Value>> =
        real.fields.iter().map(|f| f.default.clone()).collect();
    assert_eq!(
        defaults,
        [
            Some(atlas_reflect::Value::Float(3.0)),
            Some(atlas_reflect::Value::Float(2.1)),
            Some(atlas_reflect::Value::Float(f64::from(2.1_f32))),
            Some(atlas_reflect::Value::Float(2.1)),
        ]
    );
    // `range` with its minimum above its maximum is refused at the attribute.
    let (code, _, at) =
        only_diagnostic("[export, range(5, 1)] int a = 2;\n[behaviour] void tick() {}");
    assert_eq!(
        (code.as_str(), at.as_str()),
        ("ATL-LANG-0026", "range(5, 1)")
    );
    // Wrong arguments are refused with what the attribute takes.
    for bad in [
        "[export, range(1)] int a = 2;",
        "[export, step(0)] int a = 2;",
        "[export, unit(3)] int a = 2;",
        "[export(1)] int a = 2;",
        "[export, group(\"a\\n\")] int a = 2;",
    ] {
        let text = format!("{bad}\n[behaviour] void tick() {{}}");
        assert_eq!(codes_of(&text), ["ATL-LANG-0028"], "{bad}");
    }
    // A repeated attribute (other than `was`) is refused.
    assert_eq!(
        codes_of("[export, step(1), step(2)] int a = 2;\n[behaviour] void tick() {}"),
        ["ATL-LANG-0023"]
    );
}

#[test]
fn doc_comment_becomes_the_tooltip() {
    let compiled = atlas_script_as::compile(
        "test.as",
        "/// Metres per second.
        ///   Never negative.
        [export] float speed = 2.0f;

        /// Not directly above.

        [export] float gap = 1.0f;
        // A plain comment.
        [export] float plain = 1.0f;
        //// Four slashes are a plain comment too.
        [export] float four = 1.0f;
        /// Without a block.
        [export] float last = 1.0f;
        [behaviour] void tick() {}",
    );
    assert!(
        compiled.diagnostics.is_empty(),
        "{:?}",
        compiled.diagnostics
    );
    let docs: Vec<Option<&str>> = compiled.fields.iter().map(|f| f.doc.as_deref()).collect();
    assert_eq!(
        docs,
        [
            Some("Metres per second.\n  Never negative."),
            None,
            None,
            None,
            Some("Without a block."),
        ]
    );
}

#[test]
fn unknown_attribute_is_a_coded_error() {
    let (code, message, at) =
        only_diagnostic("[export, colour] int a = 1;\n[behaviour] void tick() {}");
    assert_eq!(code, "ATL-LANG-0022");
    assert_eq!(at, "colour");
    assert!(message.contains("colour"), "{message}");
    // The rest of the file is still read: the field is listed.
    let compiled = atlas_script_as::compile(
        "t.as",
        "[export, colour] int a = 1;\n[behaviour] void tick() {}",
    );
    assert_eq!(compiled.fields.len(), 1);
}

#[test]
fn export_on_a_local_is_refused() {
    let (code, message, at) = only_diagnostic(
        "[behaviour] void tick() {\n    [export] int count = 0;\n    count += 1;\n}",
    );
    assert_eq!((code.as_str(), at.as_str()), ("ATL-LANG-0023", "export"));
    assert!(message.contains("local"), "{message}");
    // On a function, a `const` and a function other than `tick`.
    for (text, place) in [
        (
            "[export] int f() { return 1; }\n[behaviour] void tick() {}",
            "function",
        ),
        (
            "[export] const int a = 1;\n[behaviour] void tick() {}",
            "const",
        ),
        ("[behaviour] int a = 1;", "variable"),
        ("[behaviour] void step() {}", "tick"),
        ("[range(0, 1)] double a = 0.5;", "not exported"),
    ] {
        let (code, message, _) = only_diagnostic(text);
        assert_eq!(code, "ATL-LANG-0023", "{text}");
        assert!(message.contains(place), "{text}: {message}");
    }
    // The tree keeps every byte of the block.
    let text = "void f() { [export] int a = 1; }";
    let tree = atlas_script_as::parse("t.as", text).tree;
    let joined: String = tree.tokens().iter().map(|t| tree.text_of(t)).collect();
    assert_eq!(joined, text);
}

#[test]
fn export_needs_a_behaviour_tick() {
    let (code, message, at) = only_diagnostic("[export] float speed = 2.0f;\nvoid tick() {}");
    assert_eq!((code.as_str(), at.as_str()), ("ATL-LANG-0027", "speed"));
    assert!(message.contains("speed"), "{message}");
    // Reported once, at the first field.
    assert_eq!(
        codes_of("[export] float a = 2.0f;\n[export] float b = 2.0f;"),
        ["ATL-LANG-0027"]
    );
}

#[test]
fn non_constant_default_is_refused() {
    let (code, _, at) =
        only_diagnostic("[export] float speed = 1.0f + 2.0f;\n[behaviour] void tick() {}");
    assert_eq!(
        (code.as_str(), at.as_str()),
        ("ATL-LANG-0025", "1.0f + 2.0f")
    );
    // A negated literal is a constant; a plain module variable may still compute its value.
    assert!(
        codes_of("[export] int a = -2;\nint b = a + 1;\n[behaviour] void tick() {}").is_empty()
    );
}

/// A text is a field as a number is (ATS-3): its literal is the default, escapes read.
#[test]
fn a_string_is_an_exported_field() {
    let script = load(
        "[export, was(\"title\")] string name = \"a\\n\" 'b';\n[export] string empty;\n[behaviour] void tick() { name += \"!\"; }",
    );
    let fields = script.exported();
    let shown: Vec<_> = fields
        .iter()
        .map(|f| (f.name.as_str(), f.type_name.as_str(), f.default.clone()))
        .collect();
    let text = |t: &str| Some(Value::Str(t.to_owned()));
    let expected = [
        ("name", "String", text("a\nb")),
        ("empty", "String", text("")),
    ];
    assert_eq!(shown, expected);
    assert_eq!(fields[0].was, ["title"]);
}

#[test]
fn an_export_names_the_slice_that_brings_its_type() {
    let (code, message, _) = only_diagnostic("[export] vec3 at;\n[behaviour] void tick() {}");
    assert_eq!(code, "ATL-LANG-0024");
    assert!(
        message.contains("S3") && message.contains("IN-11"),
        "{message}"
    );
    let (code, message, _) = only_diagnostic("[export] int[] list;\n[behaviour] void tick() {}");
    assert_eq!(code, "ATL-LANG-0024");
    assert!(message.contains("IN-12"), "{message}");
}

#[test]
fn metadata_survives_the_formatter() {
    let text = "/// Doc.\n[export,range( 0,20 ),unit(\"m/s\")]\nfloat x=1.0f;\n\
                [behaviour]\nvoid tick(){}\n";
    let pretty = atlas_script_as::format("t.as", text).unwrap();
    // The block stays before its declaration, on the declaration's line (L-script-as-04).
    assert_eq!(
        pretty,
        "/// Doc.\n[export, range(0, 20), unit(\"m/s\")] float x = 1.0f;\n\
         [behaviour] void tick() {}\n"
    );
    assert_eq!(atlas_script_as::format("t.as", &pretty).unwrap(), pretty);
    let before = atlas_script_as::compile("t.as", text);
    let after = atlas_script_as::compile("t.as", &pretty);
    assert!(after.diagnostics.is_empty(), "{:?}", after.diagnostics);
    assert_eq!(before.fields, after.fields);
    assert_eq!(after.fields[0].doc.as_deref(), Some("Doc."));
}
