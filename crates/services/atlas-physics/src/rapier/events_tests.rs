//! The backend keeps its own event buffer: a step makes no channel and allocates no new one.

use atlas_math::Vec3;

use super::RapierBackend;
use crate::{BodyDesc, BodyKind, PhysicsBackend, PhysicsSettings, Shape};

#[test]
fn a_step_creates_no_event_channels() {
    let mut world = RapierBackend::new(PhysicsSettings::default()).unwrap();
    let ground = BodyDesc::new(
        BodyKind::Static,
        Shape::Box {
            half_extents: Vec3::new(50.0, 0.5, 50.0),
        },
        Vec3::new(0.0, -0.5, 0.0),
    );
    world.add_body(&ground).unwrap();
    for i in 0..4_u8 {
        let mut desc = BodyDesc::new(
            BodyKind::Dynamic,
            Shape::Box {
                half_extents: Vec3::splat(0.5),
            },
            Vec3::new(atlas_math::Real::from(i) * 2.0, 0.49, 0.0),
        );
        desc.impulse_events = Some(0.0);
        world.add_body(&desc).unwrap();
    }
    world.step().unwrap();
    assert_eq!(world.contact_impulses().len(), 4, "each cube on the ground");
    // The events of a step land in the buffer the backend holds, and are drained by it.
    let (capacity, address) = world.force_events.held();
    assert!(capacity >= 4);
    for _ in 0..30 {
        world.step().unwrap();
        assert_eq!(world.force_events.held(), (capacity, address));
        assert_eq!(world.force_events.pending(), 0);
    }
}
