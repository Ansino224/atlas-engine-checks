//! Tests of the response matrix: the table, its text form in the settings, the coded errors, the
//! world applying it, and a fuzz-lite run of the reader over random text.

use atlas_config::{Config, Layer};
use atlas_jobs::JobSystem;
use proptest::prelude::*;

use crate::{
    Collider, CollisionSettings, CollisionWorld, Response, ResponseMatrix, SensorEvent,
    SensorEventKind, Shape,
};

fn config() -> Config {
    let mut config = Config::new(Vec::new()).unwrap();
    config.register_system::<CollisionSettings>().unwrap();
    config
}

fn configured(names: &str, entries: &str) -> Config {
    let mut c = config();
    c.set(Layer::Project, "collision.layer_names", names.into())
        .unwrap();
    c.set(Layer::Project, "collision.response", entries.into())
        .unwrap();
    c
}

#[test]
fn the_table_is_symmetric_and_collides_by_default() {
    let mut m = ResponseMatrix::new();
    assert!(m.is_default());
    assert_eq!(m.response(0b1, 0b10), Response::Collide);
    assert!(m.set(0, 1, Response::Ignore));
    assert!(m.set(2, 2, Response::Sense));
    assert!(!m.set(32, 0, Response::Ignore), "only 32 layers");
    assert!(!m.is_default());
    assert_eq!(
        (m.get(0, 1), m.get(1, 0)),
        (Response::Ignore, Response::Ignore)
    );
    assert_eq!(m.get(2, 2), Response::Sense);
    assert_eq!(m.get(0, 2), Response::Collide);
    // A collider on several layers takes the most permissive answer of its layer pairs.
    assert_eq!(m.response(0b001, 0b010), Response::Ignore);
    assert_eq!(m.response(0b101, 0b010), Response::Collide);
    assert_eq!(m.response(0b100, 0b100), Response::Sense);
    assert_eq!(m.response(0b100, 0b110), Response::Collide);
    assert_eq!(m.response(0, 0b1), Response::Ignore, "no layers, no pairs");
    // Setting back to collide restores the default.
    m.set(0, 1, Response::Collide);
    m.set(2, 2, Response::Collide);
    assert!(m.is_default());
}

#[test]
fn response_matrix_ignores_and_senses_by_layer_pair() {
    let settings = configured(
        "solid, probe, passive",
        "solid:passive=ignore, probe:solid=sense",
    )
    .read::<CollisionSettings>();
    let mut expected = ResponseMatrix::new();
    expected.set(0, 2, Response::Ignore);
    expected.set(0, 1, Response::Sense);
    assert_eq!(settings.response, expected);
    let mut world = CollisionWorld::<2>::with_settings(&settings);
    let at = |id, layer: u32, x| Collider::new(id, Shape::ball(1.0), [x, 0.0]).layers(1 << layer);
    world.add(at(1, 0, 0.0)).unwrap(); // solid
    world.add(at(2, 2, 0.5)).unwrap(); // passive: ignored by solid
    world.add(at(3, 1, -0.5)).unwrap(); // probe: senses solid
    world.add(at(4, 0, 1.0)).unwrap(); // solid: collides with solid
    let jobs = JobSystem::new(2).unwrap();
    world.step(&jobs).unwrap();
    let pairs: Vec<(u32, u32)> = world.contacts().iter().map(|c| (c.a, c.b)).collect();
    // 2 and 4 (passive and solid) are ignored too; 2 and 3 (passive and probe) collide.
    assert_eq!(pairs, vec![(1, 4), (2, 3)]);
    let enter = |sensor, other| SensorEvent {
        kind: SensorEventKind::Enter,
        sensor,
        other,
    };
    assert_eq!(
        world.take_events(),
        vec![enter(1, 3), enter(3, 1), enter(3, 4), enter(4, 3)],
        "a sensing pair reports both ways"
    );
    // Turning the matrix off on a running world brings the ignored pairs back.
    world.configure(&CollisionSettings::default());
    world.step(&jobs).unwrap();
    let pairs: Vec<(u32, u32)> = world.contacts().iter().map(|c| (c.a, c.b)).collect();
    assert_eq!(pairs, vec![(1, 2), (1, 3), (1, 4), (2, 3), (2, 4), (3, 4)]);
}

#[test]
fn unknown_layer_in_the_matrix_is_a_coded_error() {
    let c = configured("solid, probe", "solid:missing=ignore");
    let error = CollisionSettings::try_read(&c).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-COLL-0003");
    assert!(error.to_string().contains("missing"), "{error}");
    assert_eq!(
        c.read::<CollisionSettings>().response,
        ResponseMatrix::new(),
        "the infallible reader keeps the default table"
    );
    // Numbers name layers too, but only 0 to 31.
    assert!(CollisionSettings::try_read(&configured("", "0:31=ignore")).is_ok());
    let error = CollisionSettings::try_read(&configured("", "0:32=ignore")).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-COLL-0003");
    for (names, entries) in [
        ("solid", "solid-solid=ignore"),
        ("solid", "solid:solid=bounce"),
        ("solid", "solid:solid"),
        ("solid, solid", ""),
        ("Solid", ""),
        (
            "a,b,c,d,e,f,g,h,i,j,k,l,m,n,o,p,q,r,s,t,u,v,w,x,y,z,aa,ab,ac,ad,ae,af,ag",
            "",
        ),
    ] {
        let error = CollisionSettings::try_read(&configured(names, entries)).unwrap_err();
        assert_eq!(
            error.code().to_string(),
            "ATL-COLL-0004",
            "{names:?} {entries:?}"
        );
    }
    assert_eq!(
        CollisionSettings::try_read(&configured(" solid ,probe ", " probe : solid = sense ,"))
            .unwrap()
            .response
            .get(0, 1),
        Response::Sense,
        "spaces and a trailing comma are fine"
    );
}

#[test]
fn the_matrix_is_simulation_data_in_the_configuration_hash() {
    let base = config().config_hash();
    let c = configured("solid", "solid:solid=sense");
    assert_ne!(
        c.config_hash(),
        base,
        "it changes contacts, so replays must see it"
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    /// Fuzz-lite: any text in either key never panics, and a table that reads is symmetric.
    #[test]
    fn the_reader_never_panics_and_what_it_reads_is_symmetric(
        names in "[a-z0-9_ ,:=-]{0,40}",
        entries in "[a-z0-9_ ,:=-]{0,60}",
        raw in ".{0,40}",
    ) {
        for (n, e) in [(names.as_str(), entries.as_str()), (raw.as_str(), raw.as_str()), ("", raw.as_str())] {
            if let Ok(m) = ResponseMatrix::parse(n, e) {
                for a in 0..32 {
                    for b in 0..32 {
                        prop_assert_eq!(m.get(a, b), m.get(b, a));
                    }
                }
            }
        }
    }
}
