//! Turning the scene into a picture, and the mouse into a camera.

use atlas_core::Result;
use atlas_math::{Transform, Vec3};
use atlas_platform::{InputState, MouseButton};
use atlas_render::{Camera, DrawItem, Light, MeshData, Renderer, SceneLighting, SunShadow};
use atlas_rhi::{Gpu, Texture, TextureFormat, TextureUsage};

use crate::scene::{Cube, Engine, Figures, Scene, GROUND_THICK, HALF};

/// Radians for a pixel of the mouse.
const TURN: f64 = 0.005;
/// How much nearer a line of the wheel brings the camera.
const ZOOM: f64 = 0.9;
/// The camera's angle over the horizon: never level with the ground, never straight down.
const PITCH: (f64, f64) = (0.03, 1.5);
/// The camera's distance, metres.
const DISTANCE: (f64, f64) = (3.0, 500.0);
/// The part of its light a cube that sleeps keeps.
const ASLEEP: f32 = 0.45;
/// The colours of the cubes (linear), one after the other.
const COLORS: [[f32; 3]; 4] = [
    [0.80, 0.30, 0.10],
    [0.85, 0.55, 0.15],
    [0.15, 0.45, 0.60],
    [0.70, 0.68, 0.60],
];
const GROUND_COLOR: [f32; 4] = [0.30, 0.32, 0.35, 1.0];
/// The light travels this way.
const SUN: Vec3 = Vec3::new(-0.5, -1.0, -0.35);
/// The fewest samples that smooth an edge, which every device has.
const SAMPLES: u32 = 4;

/// The camera, turning about the pile.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Orbit {
    pub target: Vec3,
    yaw: f64,
    pitch: f64,
    distance: f64,
}

impl Orbit {
    /// Looks at a pile whose block has `side` cubes a side.
    pub fn around(side: u32) -> Self {
        let side = f64::from(side);
        Self {
            target: Vec3::new(0.0, side * 0.45, 0.0),
            yaw: 0.6,
            pitch: 0.35,
            distance: (side * 3.8).clamp(DISTANCE.0, DISTANCE.1),
        }
    }

    /// The right button held turns it, the wheel brings it nearer.
    pub fn steer(&mut self, input: &InputState) {
        if input.mouse_down(MouseButton::Right) {
            let (dx, dy) = input.mouse_delta();
            self.yaw += dx * TURN;
            self.pitch = (self.pitch + dy * TURN).clamp(PITCH.0, PITCH.1);
        }
        let zoom = ZOOM.powf(input.scroll().1);
        self.distance = (self.distance * zoom).clamp(DISTANCE.0, DISTANCE.1);
    }

    pub fn camera(&self) -> Camera {
        let (up, level) = self.pitch.sin_cos();
        let (x, z) = self.yaw.sin_cos();
        let away = Vec3::new(x * level, up, z * level);
        Camera::looking_at(self.target + away * self.distance, self.target, Vec3::Y)
    }
}

/// The title bar: whose engine it is, and the figures.
pub fn title(engine: Engine, figures: Figures) -> String {
    let name = match engine {
        Engine::Own => "Atlas physics",
        Engine::Rapier => "Rapier",
    };
    let Figures {
        step_ms,
        awake,
        asleep,
        threads,
    } = figures;
    format!("{name} | {step_ms:.1} ms | {awake} awake | {asleep} asleep | {threads} threads")
}

/// The colour of the cube number `index`, darker while it sleeps.
pub fn color(index: usize, cube: &Cube) -> [f32; 4] {
    let [r, g, b] = COLORS[index % COLORS.len()];
    let light = if cube.asleep { ASLEEP } else { 1.0 };
    [r * light, g * light, b * light, 1.0]
}

/// What draws the scene.
pub struct Picture {
    renderer: Renderer,
    /// A box of one metre, drawn as every cube and, stretched, as the ground.
    mesh: usize,
    format: TextureFormat,
    items: Vec<DrawItem>,
}

impl Picture {
    pub fn new(gpu: &Gpu, format: TextureFormat) -> Result<Self> {
        let mut renderer = Renderer::with_samples(gpu, format, SAMPLES)?;
        renderer.set_sun_shadow(Some(SunShadow::default()));
        renderer.set_lighting(Some(SceneLighting {
            zenith: [0.10, 0.22, 0.45],
            horizon: [0.45, 0.55, 0.65],
            ground: [0.10, 0.10, 0.11],
            sun_color: [1.0, 0.95, 0.85],
            sun_intensity: 1.0,
            ground_color: [0.30, 0.32, 0.35],
            ..SceneLighting::default()
        }));
        let mesh = renderer.add_mesh(gpu, &MeshData::cuboid([HALF as f32; 3]))?;
        Ok(Self {
            renderer,
            mesh,
            format,
            items: Vec::new(),
        })
    }

    pub fn draw(
        &mut self,
        gpu: &Gpu,
        target: &Texture,
        scene: &Scene,
        camera: &Camera,
    ) -> Result<()> {
        let mesh = self.mesh;
        let item = |transform: Transform, color| DrawItem {
            mesh,
            matrix: transform.matrix(),
            color,
            texture: None,
            material: None,
        };
        let wide = 2.0 * scene.ground_half();
        let ground = Transform {
            translation: Vec3::new(0.0, -GROUND_THICK, 0.0),
            scale: Vec3::new(wide, 2.0 * GROUND_THICK, wide),
            ..Transform::default()
        };
        self.items.clear();
        self.items.push(item(ground, GROUND_COLOR));
        let cubes = scene.cubes().iter().enumerate();
        self.items
            .extend(cubes.map(|(i, cube)| item(scene.pose(cube), color(i, cube))));
        let light = Light {
            direction: SUN,
            ambient: 0.6,
        };
        let clear = [0.0, 0.0, 0.0, 1.0];
        self.renderer
            .render(gpu, target, camera, &light, &self.items, clear)
    }

    /// The picture as rows of RGBA bytes, drawn without a window.
    pub fn pixels(
        &mut self,
        gpu: &Gpu,
        scene: &Scene,
        camera: &Camera,
        size: (u32, u32),
    ) -> Result<Vec<u8>> {
        let usage = TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC;
        let target = gpu.create_texture("picture", size.0, size.1, self.format, usage)?;
        self.draw(gpu, &target, scene, camera)?;
        gpu.read_texture(&target)
    }
}
