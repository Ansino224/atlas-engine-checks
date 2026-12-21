//! The `anim_graph` document (AN-6): every field read, every refusal coded with its path, and
//! damaged text never panics the reader.

#![expect(clippy::float_cmp, reason = "the values are exact")]

use atlas_anim::{BlendPoint, Compare, Motion, ParamValue, Test};
use atlas_core::fuzz::mutations;

use crate::anim_graph_of;

const LOCOMOTION: &str = include_str!("../tests/fixtures/formats/anim_graph/v1/locomotion.atl");

#[test]
fn anim_graph_document_reads_every_field() {
    let graph = anim_graph_of("locomotion.atl", LOCOMOTION).unwrap();
    let names: Vec<&str> = graph.parameters.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["speed", "grounded", "jump"]);
    assert_eq!(graph.parameters[0].default, ParamValue::Float(0.0));
    assert_eq!(graph.parameters[2].default, ParamValue::Trigger);
    assert_eq!(graph.states[0].motion, Motion::Clip("Idle".to_owned()));
    assert_eq!(graph.states[0].speed, 1.0, "speed defaults to one");
    assert!(graph.states[0].looping, "a state loops by default");
    assert_eq!(
        graph.states[1].motion,
        Motion::Blend1d {
            param: "speed".to_owned(),
            points: vec![
                BlendPoint {
                    at: 0.0,
                    clip: "Idle".to_owned()
                },
                BlendPoint {
                    at: 2.0,
                    clip: "Walk".to_owned()
                },
            ],
        }
    );
    let first = &graph.transitions[0];
    assert_eq!((first.from.as_str(), first.to.as_str()), ("idle", "move"));
    assert_eq!(first.conditions[0].param, "speed");
    assert_eq!(first.conditions[0].test, Test::Float(Compare::Greater, 0.1));
    assert_eq!(
        graph.transitions[1].conditions[0].test,
        Test::Float(Compare::LessEq, 0.1)
    );
    assert_eq!(graph.transitions[4].conditions[0].test, Test::Bool(true));
    assert_eq!(first.exit_time, None);
    assert_eq!(first.fade, 0.25);
    // Every operator and a fade left out.
    let text = "//! atlas anim_graph 1\n{ parameters: [ { name: \"x\", kind: \"float\" } ], \
        states: [ { name: \"a\", clip: \"A\" } ], transitions: [ { from: \"a\", to: \"a\", when: [ \
        { param: \"x\", op: \"<\", value: 1 }, { param: \"x\", op: \">=\", value: -2 } ] } ] }\n";
    let graph = anim_graph_of("ops.atl", text).unwrap();
    assert_eq!(graph.parameters[0].default, ParamValue::Float(0.0));
    let tests: Vec<Test> = graph.transitions[0]
        .conditions
        .iter()
        .map(|c| c.test)
        .collect();
    assert_eq!(
        tests,
        [
            Test::Float(Compare::Less, 1.0),
            Test::Float(Compare::GreaterEq, -2.0)
        ]
    );
    assert_eq!(graph.transitions[0].fade, 0.0);
}

#[test]
fn anim_graph_refuses_bad_documents_with_a_path() {
    let cases = [
        ("kind: \"float\"", "kind: \"number\"", "parameters[0].kind"),
        (
            "{ name: \"jump\", kind: \"trigger\" }",
            "{ kind: \"trigger\" }",
            "parameters[2].name",
        ),
        ("default: true", "default: 1", "parameters[1].default"),
        ("loop: false", "loop: 0", "states[jump].loop"),
        ("speed: 1.25", "speed: \"fast\"", "states[move].speed"),
        (
            "{ name: \"idle\", clip: \"Idle\" }",
            "{ name: \"idle\" }",
            "states[idle]",
        ),
        (
            "{ name: \"idle\", clip: \"Idle\" }",
            "{ name: \"idle\", clip: \"Idle\", blend: { by: \"speed\", points: [] } }",
            "states[idle]",
        ),
        ("by: \"speed\"", "by: 3", "states[move].blend.by"),
        (
            "{ at: 2.0, clip: \"Walk\" }",
            "{ at: 2.0 }",
            "states[move].blend.points[1].clip",
        ),
        ("op: \">\"", "op: \"=>\"", "transitions[0].when[0].op"),
        (
            "value: 0.1 } ], fade: 0.25",
            "} ], fade: 0.25",
            "transitions[0].when[0]",
        ),
        ("is: true", "is: \"yes\"", "transitions[4].when[0].is"),
        (
            "exit_time: 1.0",
            "exit_time: \"end\"",
            "transitions[4].exit_time",
        ),
        ("from: \"jump\"", "frm: \"jump\"", "transitions[4]"),
        ("  transitions: [", "  extra: 1,\n  transitions: [", "extra"),
    ];
    for (from, to, path) in cases {
        assert!(LOCOMOTION.contains(from), "{from}");
        let text = LOCOMOTION.replacen(from, to, 1);
        let error = anim_graph_of("bad.atl", &text).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-ANIM-0010", "{path}: {error}");
        let message = error.to_string();
        assert!(message.contains(path), "{path}: {message}");
        assert!(message.contains("bad.atl"), "{path}: {message}");
    }
    // Another document type, another version, and text that is not a document.
    let error = anim_graph_of("x.atl", "//! atlas import 1\n{}\n").unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-ANIM-0010");
    let error = anim_graph_of("x.atl", "//! atlas anim_graph 9\n{}\n").unwrap_err();
    assert!(
        error.code().to_string().starts_with("ATL-FORMAT-"),
        "{error}"
    );
    let error = anim_graph_of("x.atl", "states: [").unwrap_err();
    assert!(
        error.code().to_string().starts_with("ATL-FORMAT-"),
        "{error}"
    );
}

#[test]
fn damaged_anim_graphs_never_panic_the_reader() {
    let mut read = 0;
    for bytes in mutations(LOCOMOTION.as_bytes(), 3_000) {
        let Ok(text) = String::from_utf8(bytes) else {
            continue;
        };
        match anim_graph_of("fuzz.atl", &text) {
            Ok(_) => read += 1,
            Err(error) => {
                let code = error.code().to_string();
                assert!(
                    code.starts_with("ATL-ANIM-") || code.starts_with("ATL-FORMAT-"),
                    "{error}"
                );
            }
        }
    }
    assert!(read > 0, "some damage leaves a readable document");
}
