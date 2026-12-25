//! The `anim_state` section of a save: the fixture of every version reads, the text is written as
//! the fixture, every number comes back bit for bit, and a section that is not one is a coded
//! error.

use atlas_anim::{BoneTransform, ParamValue};
use proptest::prelude::*;

use super::{anim_state_of, anim_state_text, AnimState, Named, NamedFade, NamedFrom, SavedGraph};
use crate::anim::ParamCall;

const V1: &str = include_str!("../tests/fixtures/formats/anim_state/v1/graphs.atl");

fn named(state: &str, phase: f32, cycles: u32) -> Named {
    Named {
        state: state.to_owned(),
        phase,
        cycles,
    }
}

fn graph(entity: (u32, u32), id: &str, current: Named, fade: NamedFade) -> SavedGraph {
    SavedGraph {
        entity,
        id: id.to_owned(),
        model: "models/rig.gltf".to_owned(),
        graph: "anims/hero.atl".to_owned(),
        params: Vec::new(),
        current,
        fade: Some(fade),
    }
}

fn state() -> AnimState {
    let mut hero = graph(
        (1, 0),
        "ent_hero1",
        named("move", 0.25, 3),
        NamedFade {
            from: NamedFrom::State(named("idle", 0.5, 1)),
            elapsed: 0.125,
            duration: 0.25,
        },
    );
    hero.params = vec![
        ("speed".to_owned(), ParamValue::Float(1.5)),
        ("grounded".to_owned(), ParamValue::Bool(false)),
    ];
    let bones = vec![
        BoneTransform {
            translation: [0.0, 1.0, -2.5],
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0, 1.0, 1.0],
        },
        BoneTransform {
            translation: [0.5, 0.0, 0.0],
            rotation: [0.0, 0.25, 0.0, 0.75],
            scale: [1.0, 2.0, 1.0],
        },
    ];
    let other = graph(
        (4, 2),
        "ent_other1",
        named("jump", 0.0, 0),
        NamedFade {
            from: NamedFrom::Frozen(bones, 0.75),
            elapsed: 0.0625,
            duration: 0.5,
        },
    );
    AnimState {
        graphs: vec![hero, other],
        pending: vec![
            ((1, 0), ParamCall::Float("speed".to_owned(), 0.1)),
            ((1, 0), ParamCall::Bool("grounded".to_owned(), true)),
            ((4, 2), ParamCall::Trigger("jump".to_owned())),
        ],
    }
}

#[test]
fn old_anim_state_fixtures_load() {
    assert_eq!(anim_state_of("slot", V1.as_bytes()).unwrap(), state());
    assert_eq!(anim_state_text(&state()).unwrap(), V1, "as it is written");
    let none = AnimState::default();
    let text = anim_state_text(&none).unwrap();
    assert_eq!(anim_state_of("slot", text.as_bytes()).unwrap(), none);
}

#[test]
fn what_is_not_an_anim_state_is_refused() {
    let refused = [
        "not a document".to_owned(),
        V1.replace("anim_state 1", "clock_state 1"),
        V1.replace("anim_state 1", "anim_state 2"),
        V1.replace("phase: 0.25,", "phase: \"x\","),
        V1.replace("bool: false,", "bool: false,\n          float: 1.0,"),
        V1.replace("bool: false,", "bool: 1,"),
        V1.replace("trigger: true,", "trigger: false,"),
        V1.replace("name: \"jump\",", ""),
        V1.replace("cycles: 3,", "cycles: -3,"),
        V1.replace("from: \"idle\",", "from: \"idle\",\n        frozen: [],"),
        V1.replace(
            "[0.5, 0.0, 0.0, 0.0, 0.25, 0.0, 0.75, 1.0, 2.0, 1.0]",
            "[0.5]",
        ),
        V1.replace("elapsed: 0.125,", ""),
        V1.replace("id: \"ent_hero1\",", "id: 3,"),
        V1.replace("index: 4,", "index: 4294967296,"),
        V1.replace("  pending: [", "  pending: 3,\n  old: ["),
        V1.replace("float: 1.5,", "float: 1e300,"),
    ];
    for text in &refused {
        assert_ne!(text, V1);
        let error = anim_state_of("slot", text.as_bytes()).unwrap_err();
        assert!(error.code().to_string().starts_with("ATL-"), "{text}");
    }
}

proptest! {
    #[test]
    fn every_number_comes_back_bit_for_bit(
        phase in any::<f32>().prop_filter("finite", |f| f.is_finite()),
        bone in proptest::array::uniform10(any::<f32>().prop_filter("finite", |f| f.is_finite())),
        weight in 0.0_f64..=1.0,
        request in any::<f64>().prop_filter("finite", |f| f.is_finite()),
        cycles in any::<u32>(),
    ) {
        let mut state = state();
        state.graphs[0].current.phase = phase;
        state.graphs[0].current.cycles = cycles;
        let transform = BoneTransform {
            translation: [bone[0], bone[1], bone[2]],
            rotation: [bone[3], bone[4], bone[5], bone[6]],
            scale: [bone[7], bone[8], bone[9]],
        };
        let weight = weight as atlas_math::Real;
        state.graphs[1].fade = Some(NamedFade {
            from: NamedFrom::Frozen(vec![transform], weight),
            elapsed: phase.abs(),
            duration: phase,
        });
        state.pending[0].1 = ParamCall::Float("speed".to_owned(), request);
        let text = anim_state_text(&state).unwrap();
        let back = anim_state_of("slot", text.as_bytes()).unwrap();
        prop_assert_eq!(format!("{back:?}"), format!("{state:?}"));
    }
}
