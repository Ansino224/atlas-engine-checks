//! The pile that `benches/pile.rs` times on both backends, here so a test runs the same bodies.

use atlas_math::{Real, Vec3};
use atlas_physics::{BodyDesc, BodyKind, Shape};

/// How many cubes stand on each other.
pub const LAYERS: u8 = 10;

/// A ground and `across` by `along` columns of unit cubes, a centimetre apart, each layer shifted
/// a little so the block slumps. The ground comes first.
pub fn descs(across: u8, along: u8, can_sleep: bool) -> Vec<BodyDesc> {
    let half = Real::from(across.max(along).max(25)) * 2.0;
    let slab = Shape::Box {
        half_extents: Vec3::new(half, 0.5, half),
    };
    let mut descs = vec![BodyDesc::new(BodyKind::Static, slab, -0.5 * Vec3::Y)];
    for layer in 0..LAYERS {
        let shift = Real::from(layer % 3) * 0.2;
        for i in 0..u16::from(across) * u16::from(along) {
            let (x, z) = (i % u16::from(across), i / u16::from(across));
            let position = Vec3::new(
                Real::from(x) * 1.01 + shift,
                0.505 + Real::from(layer) * 1.01,
                Real::from(z) * 1.01 + shift * 0.5,
            );
            let cube = Shape::Box {
                half_extents: Vec3::splat(0.5),
            };
            let mut desc = BodyDesc::new(BodyKind::Dynamic, cube, position);
            desc.can_sleep = can_sleep;
            descs.push(desc);
        }
    }
    descs
}
