//! Debug shapes made of debug lines (moved out of `renderer.rs` to keep it under the file limit).

use atlas_math::{Real, Transform, Vec3};

use crate::Renderer;

impl Renderer {
    /// Queues the twelve edges of an axis-aligned box.
    pub fn debug_aabb(&mut self, min: Vec3, max: Vec3, color: [f32; 4]) {
        let corner = |i: usize| {
            Vec3::new(
                if i & 1 == 0 { min.x } else { max.x },
                if i & 2 == 0 { min.y } else { max.y },
                if i & 4 == 0 { min.z } else { max.z },
            )
        };
        for i in 0..8_usize {
            for bit in [1_usize, 2, 4] {
                if i & bit == 0 {
                    self.debug_line(corner(i), corner(i | bit), color);
                }
            }
        }
    }

    /// Queues three lines from the origin of `transform` along its local x (red), y (green)
    /// and z (blue) axes, `length` long: the usual orientation gizmo.
    pub fn debug_axes(&mut self, transform: &Transform, length: Real) {
        let origin = transform.translation;
        for (axis, color) in [
            (Vec3::X, [1.0, 0.0, 0.0, 1.0]),
            (Vec3::Y, [0.0, 1.0, 0.0, 1.0]),
            (Vec3::Z, [0.0, 0.0, 1.0, 1.0]),
        ] {
            self.debug_line(origin, origin + transform.rotation * axis * length, color);
        }
    }
}
