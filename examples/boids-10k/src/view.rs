//! Turning the flock into things to draw.

use atlas_math::{Quat, Transform, Vec3};
use atlas_render::{Camera, DrawItem, Light};

use crate::flock::Flock;

/// Rotation that turns the cone axis (`+Z`) towards `velocity`; identity for a stopped boid.
pub fn orientation(velocity: Vec3) -> Quat {
    match velocity.try_normalize() {
        Some(direction) => Quat::from_rotation_arc(Vec3::Z, direction),
        None => Quat::IDENTITY,
    }
}

/// Colour from the heading, so a flock that aligns also shows one colour.
pub fn heading_color(velocity: Vec3) -> [f32; 4] {
    let direction = velocity.normalize_or_zero();
    [
        (direction.x * 0.5 + 0.5) as f32,
        (direction.y * 0.5 + 0.5) as f32,
        (direction.z * 0.5 + 0.5) as f32,
        1.0,
    ]
}

/// Fills `items` (reusing its allocation) with one instance of `mesh` per boid.
pub fn draw_items(flock: &Flock, mesh: usize, items: &mut Vec<DrawItem>) {
    items.clear();
    items.extend(
        flock
            .positions()
            .iter()
            .zip(flock.velocities())
            .map(|(position, velocity)| DrawItem {
                mesh,
                matrix: Transform {
                    translation: *position,
                    rotation: orientation(*velocity),
                    ..Transform::default()
                }
                .matrix(),
                color: heading_color(*velocity),
                texture: None,
                material: None,
            }),
    );
}

/// Camera orbiting the world slowly, `turn` in radians.
pub fn camera(world_half: f64, turn: f64) -> Camera {
    let distance = world_half * 2.9;
    Camera::looking_at(
        Vec3::new(
            turn.cos() * distance,
            world_half * 0.7,
            turn.sin() * distance,
        ),
        Vec3::ZERO,
        Vec3::Y,
    )
}

/// Light from above and to one side.
pub fn light() -> Light {
    Light {
        direction: Vec3::new(-0.5, -1.0, -0.3),
        ambient: 0.3,
    }
}

/// Background colour (linear).
pub const CLEAR: [f64; 4] = [0.01, 0.012, 0.02, 1.0];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flock::FlockParams;

    #[test]
    fn the_cone_axis_follows_the_velocity() {
        for v in [
            Vec3::new(3.0, 0.0, 0.0),
            Vec3::new(0.0, -2.0, 0.0),
            Vec3::new(0.0, 0.0, 5.0),
            Vec3::new(0.0, 0.0, -5.0),
            Vec3::new(1.0, 2.0, -3.0),
        ] {
            let axis = orientation(v) * Vec3::Z;
            assert!(axis.dot(v.normalize()) > 1.0 - 1e-9, "{v:?} gave {axis:?}");
        }
        assert_eq!(orientation(Vec3::ZERO), Quat::IDENTITY);
    }

    #[test]
    fn colours_stay_in_range_and_follow_the_heading() {
        let a = heading_color(Vec3::new(10.0, 0.0, 0.0));
        let b = heading_color(Vec3::new(-10.0, 0.0, 0.0));
        assert!(a.iter().chain(&b).all(|c| (0.0..=1.0).contains(c)));
        assert!(a[0] > b[0], "heading +X is redder than heading -X");
        let neutral = heading_color(Vec3::ZERO);
        assert!(
            neutral[..3].iter().all(|c| (c - 0.5).abs() < 1e-6) && (neutral[3] - 1.0).abs() < 1e-6
        );
    }

    #[test]
    fn there_is_one_draw_item_per_boid_and_the_buffer_is_reused() {
        let flock = Flock::new(
            &FlockParams {
                count: 50,
                ..FlockParams::default()
            },
            4,
        )
        .unwrap();
        let mut items = Vec::new();
        draw_items(&flock, 3, &mut items);
        assert_eq!(items.len(), 50);
        assert!(items.iter().all(|i| i.mesh == 3));
        assert_eq!(items[0].matrix.w_axis.truncate(), flock.positions()[0]);
        let capacity = items.capacity();
        draw_items(&flock, 3, &mut items);
        assert_eq!((items.len(), items.capacity()), (50, capacity));
    }
}
