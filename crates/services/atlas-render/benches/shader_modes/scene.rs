//! The scene of `shader_modes.rs`: a field of tiles and 64 spheres that fill the picture, under
//! the sky, the sun with its shadow, four point lights and four spots, all of one material with
//! five textures.

use atlas_core::Result;
use atlas_math::{Mat4, Vec3};
use atlas_render::{
    Camera, DrawItem, Gpu, Grade, Light, LightKind, LocalLight, MeshData, Renderer, SceneLighting,
    SunShadow, ToneMap,
};
use atlas_rhi::{Texture, TextureFormat, TextureUsage};

use crate::variants::Variant;

const FORMAT: TextureFormat = TextureFormat::Rgba8Unorm;

/// A renderer with the scene in it and a target to draw it into.
pub struct Stage {
    /// The renderer.
    pub renderer: Renderer,
    /// What the scene is drawn into.
    pub target: Texture,
    /// The textures in the order of the standard type's slots.
    pub textures: [usize; 5],
    /// What is drawn: the mesh and its place.
    items: Vec<(usize, Mat4)>,
}

/// A picture of `side` texels a side, each texel from its place in a pattern of 4 periods.
fn pattern(side: u32, texel: impl Fn(f32, f32) -> [f32; 3]) -> Vec<u8> {
    let turn = std::f32::consts::TAU * 4.0 / side as f32;
    (0..side * side)
        .flat_map(|at| {
            let [r, g, b] = texel((at % side) as f32 * turn, (at / side) as f32 * turn);
            let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            [byte(r), byte(g), byte(b), 255]
        })
        .collect()
}

fn lights() -> Vec<LocalLight> {
    (0..8_u8)
        .map(|i| LocalLight {
            kind: if i % 2 == 0 {
                LightKind::Point
            } else {
                LightKind::Spot {
                    inner: 0.5,
                    outer: 0.9,
                }
            },
            position: Vec3::new(f64::from(i % 4) * 6.0 - 9.0, 5.0, f64::from(i / 4) * -8.0),
            direction: Vec3::new(0.1, -1.0, -0.2),
            color: [1.0, 0.8, 0.6],
            intensity: 1.0e6,
            range: 30.0,
        })
        .collect()
}

impl Stage {
    /// The scene drawn at `size`, with textures of `detail` texels a side.
    pub fn new(gpu: &Gpu, size: (u32, u32), detail: u32) -> Result<Self> {
        let mut renderer = Renderer::new(gpu, FORMAT)?;
        renderer.set_lighting(Some(SceneLighting {
            zenith: [0.2, 0.4, 0.8],
            horizon: [0.7, 0.75, 0.8],
            ground: [0.4, 0.3, 0.2],
            sun_color: [1.0, 0.95, 0.9],
            sun_intensity: 1.2,
            fog_start: 40.0,
            fog_end: 120.0,
            ..SceneLighting::default()
        }));
        renderer.set_grade(Grade {
            tone_map: ToneMap::Agx,
            ..Grade::default()
        });
        renderer.set_sun_shadow(Some(SunShadow::default()));
        renderer.set_lights(lights());
        let wave = |v: f32| 0.5 + 0.5 * v.sin();
        let bumps = |x: f32, y: f32| [0.5 + 0.2 * x.sin(), 0.5 + 0.2 * y.sin(), 0.95];
        let mut upload =
            |texels: Vec<u8>, srgb| renderer.add_texture(gpu, detail, detail, &texels, srgb);
        let textures = [
            upload(pattern(detail, |x, y| [wave(x), wave(y), 0.6]), true)?,
            upload(pattern(detail, |x, y| [1.0, wave(x + y), wave(x)]), false)?,
            upload(pattern(detail, bumps), false)?,
            upload(pattern(detail, |x, y| [wave(x) * wave(y), 1.0, 1.0]), false)?,
            upload(pattern(detail, |x, y| [wave(2.0 * x), wave(y), 0.2]), true)?,
        ];
        let tile = renderer.add_mesh(gpu, &MeshData::cuboid([2.0, 0.1, 2.0]))?;
        let sphere = renderer.add_mesh(gpu, &MeshData::uv_sphere(0.8, 24))?;
        let grid = |side: u32, step: f64, y: f64, mesh: usize| {
            (0..side * side).map(move |at| {
                let x = f64::from(at % side) - f64::from(side - 1) / 2.0;
                let z = f64::from(at / side);
                let place = Vec3::new(x * step, y, 8.0 - z * step);
                (mesh, Mat4::from_translation(place))
            })
        };
        let items = grid(24, 4.0, -0.1, tile).chain(grid(8, 2.5, 0.8, sphere));
        Ok(Self {
            items: items.collect(),
            renderer,
            target: gpu.create_texture(
                "shader modes",
                size.0,
                size.1,
                FORMAT,
                TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
            )?,
            textures,
        })
    }

    /// Adds a material of `variant` with the scene's textures.
    pub fn add(&mut self, gpu: &Gpu, variant: Variant, salt: u32) -> Result<usize> {
        let material = variant.material(salt, self.textures.map(Some))?;
        self.renderer.add_surface_material(gpu, &material)
    }

    /// Draws the scene with `material` on everything.
    pub fn draw(&mut self, gpu: &Gpu, material: usize) -> Result<()> {
        let item = |(mesh, matrix): &(usize, Mat4)| DrawItem {
            mesh: *mesh,
            matrix: *matrix,
            color: [1.0; 4],
            texture: None,
            material: Some(material),
        };
        let items: Vec<DrawItem> = self.items.iter().map(item).collect();
        let camera = Camera::looking_at(
            Vec3::new(0.0, 9.0, 13.0),
            Vec3::new(0.0, 0.0, -4.0),
            Vec3::Y,
        );
        let light = Light {
            direction: Vec3::new(0.4, -1.0, -0.3),
            ambient: 0.3,
        };
        let black = [0.0, 0.0, 0.0, 1.0];
        self.renderer
            .render(gpu, &self.target, &camera, &light, &items, black)
    }
}
