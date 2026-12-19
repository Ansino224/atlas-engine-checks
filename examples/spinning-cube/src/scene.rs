//! The demo scene: a spinning cube, an orbiting sphere and a floor.

use atlas_core::Result;
use atlas_math::{Quat, Transform, Vec3};
use atlas_render::{Camera, DrawItem, Light, MeshData, Renderer};
use atlas_rhi::{Gpu, TextureFormat, TextureUsage};

/// Mesh ids of the demo scene.
pub struct Scene {
    cube: usize,
    sphere: usize,
    floor: usize,
}

impl Scene {
    /// Uploads the meshes.
    pub fn new(renderer: &mut Renderer, gpu: &Gpu) -> Result<Self> {
        Ok(Self {
            cube: renderer.add_mesh(gpu, &MeshData::cuboid([0.8, 0.8, 0.8]))?,
            sphere: renderer.add_mesh(gpu, &MeshData::uv_sphere(0.45, 24))?,
            floor: renderer.add_mesh(gpu, &MeshData::cuboid([6.0, 0.1, 6.0]))?,
        })
    }

    /// Returns what to draw at the given animation angle (radians).
    pub fn items(&self, angle: f64) -> Vec<DrawItem> {
        let spin = Quat::from_rotation_y(angle) * Quat::from_rotation_x(angle * 0.5);
        let orbit = Vec3::new(
            angle.cos() * 2.6,
            0.3 + (angle * 2.0).sin() * 0.4,
            angle.sin() * 2.6,
        );
        vec![
            DrawItem {
                mesh: self.floor,
                matrix: Transform {
                    translation: Vec3::new(0.0, -1.6, 0.0),
                    ..Transform::default()
                }
                .matrix(),
                color: [0.55, 0.57, 0.6, 1.0],
                texture: None,
                material: None,
            },
            DrawItem {
                mesh: self.cube,
                matrix: Transform {
                    rotation: spin,
                    ..Transform::default()
                }
                .matrix(),
                color: [0.95, 0.55, 0.15, 1.0],
                texture: None,
                material: None,
            },
            DrawItem {
                mesh: self.sphere,
                matrix: Transform {
                    translation: orbit,
                    ..Transform::default()
                }
                .matrix(),
                color: [0.2, 0.5, 0.95, 1.0],
                texture: None,
                material: None,
            },
        ]
    }
}

/// The demo camera.
pub fn camera() -> Camera {
    Camera::looking_at(Vec3::new(4.0, 3.0, 6.0), Vec3::new(0.0, -0.3, 0.0), Vec3::Y)
}

/// The demo light.
pub fn light() -> Light {
    Light {
        direction: Vec3::new(-0.4, -1.0, -0.6),
        ambient: 0.25,
    }
}

/// Background colour (linear).
pub const CLEAR: [f64; 4] = [0.02, 0.025, 0.04, 1.0];

/// Renders one frame offscreen and returns its RGBA pixels, using the same format a window
/// surface prefers so the picture matches what a window shows.
pub fn snapshot(gpu: &Gpu, size: (u32, u32), angle: f64) -> Result<Vec<u8>> {
    let format = TextureFormat::Rgba8UnormSrgb;
    let mut renderer = Renderer::new(gpu, format)?;
    let scene = Scene::new(&mut renderer, gpu)?;
    let target = gpu.create_texture(
        "snapshot",
        size.0,
        size.1,
        format,
        TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
    )?;
    renderer.render(
        gpu,
        &target,
        &camera(),
        &light(),
        &scene.items(angle),
        CLEAR,
    )?;
    gpu.read_texture(&target)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gpu() -> Option<Gpu> {
        match Gpu::headless() {
            Ok(gpu) => Some(gpu),
            Err(e) => {
                eprintln!("skipping GPU test: {e}");
                None
            }
        }
    }

    #[test]
    fn the_scene_has_a_floor_a_cube_and_a_sphere_that_move_with_the_angle() {
        let Some(gpu) = gpu() else { return };
        let mut renderer = Renderer::new(&gpu, TextureFormat::Rgba8Unorm).unwrap();
        let scene = Scene::new(&mut renderer, &gpu).unwrap();
        let (a, b) = (scene.items(0.0), scene.items(1.0));
        assert_eq!(a.len(), 3);
        assert_eq!(a[0].matrix, b[0].matrix, "the floor never moves");
        assert_ne!(a[1].matrix, b[1].matrix, "the cube spins");
        assert_ne!(a[2].matrix.w_axis, b[2].matrix.w_axis, "the sphere orbits");
    }

    #[test]
    fn a_snapshot_shows_the_scene_and_changes_with_the_angle() {
        let Some(gpu) = gpu() else { return };
        let size = (160, 120);
        let first = snapshot(&gpu, size, 0.0).unwrap();
        let second = snapshot(&gpu, size, 1.2).unwrap();
        assert_eq!(first.len(), 160 * 120 * 4);
        assert_ne!(first, second, "different angles give different pictures");
        assert_eq!(
            first,
            snapshot(&gpu, size, 0.0).unwrap(),
            "same angle, same picture"
        );
        let clear_pixel = &first[0..4];
        assert!(
            first.chunks(4).filter(|p| *p != clear_pixel).count() > 1000,
            "a good part of the picture is not background"
        );
        assert!(gpu.take_errors().is_empty());
    }
}
