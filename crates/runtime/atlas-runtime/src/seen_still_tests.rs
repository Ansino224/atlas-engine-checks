//! The chunks of the world nobody writes are handed over to the renderer once (SCL-2): the picture
//! stays that of all the items, a moving camera sends nothing for them, and a chunk that is
//! written, lost with its device or without one of its objects comes back to the frame. It needs a
//! GPU adapter and skips with a message without one.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use atlas_ecs::{Entity, JobSystem, World};
use atlas_math::{Mat4, Vec3};
use atlas_render::{Camera, Light, MeshData, Renderer, SunShadow};
use atlas_rhi::{Gpu, TextureFormat, TextureUsage};
use atlas_scene::WorldMatrix;
use atlas_scene_render::{GpuObjects, Uploads};

use crate::frames::draw_mapped;
use crate::seen::SeenItems;
use crate::{Extract, Renderable, Snapshot, WorldExtract};

const SIZE: (u32, u32) = (96, 64);

fn gpu() -> Option<Gpu> {
    match Gpu::shared_headless_software() {
        Ok(gpu) => Some(gpu),
        Err(e) => {
            eprintln!("skipping the GPU test: {e}"); // api-style: allow(print) a skipped test says so
            None
        }
    }
}

/// Moves on every tick, so it is in a chunk of its own.
#[derive(Clone, Copy)]
struct Drifts;

/// `n` boxes and balls at rest, a tenth as many that drift, and what draws them.
struct Rest {
    world: World,
    /// One of those at rest.
    one: Entity,
    extract: WorldExtract,
    jobs: JobSystem,
    renderer: Renderer,
    items: SeenItems,
    objects: GpuObjects,
    tick: u64,
    earlier: Snapshot,
    later: Snapshot,
}

fn meshes(gpu: &Gpu) -> Renderer {
    let mut renderer = Renderer::new(gpu, TextureFormat::Rgba8UnormSrgb).unwrap();
    for mesh in [MeshData::cuboid([0.5; 3]), MeshData::uv_sphere(0.5, 8)] {
        renderer.add_mesh(gpu, &mesh).unwrap();
    }
    renderer
}

fn place(i: u32, y: f64) -> WorldMatrix {
    let (x, z) = (
        f64::from(i % 60) * 2.0 - 59.0,
        f64::from(i / 60) * 2.0 - 59.0,
    );
    WorldMatrix(Mat4::from_translation(Vec3::new(x, y, z)))
}

impl Rest {
    fn new(gpu: &Gpu, n: u32) -> Self {
        let mut world = World::new();
        let look = |i: u32| Renderable {
            mesh: (i % 2) as usize,
            color: [(i % 4) as f32 / 4.0, 0.7, 0.4, 1.0],
        };
        let one = world.spawn((place(0, 0.0), look(0))).unwrap();
        for i in 1..n {
            world.spawn((place(i, 0.0), look(i))).unwrap();
        }
        for i in 0..n / 10 {
            world.spawn((place(i * 7, 2.0), look(i), Drifts)).unwrap();
        }
        let light = Light {
            direction: Vec3::new(0.6, -1.0, -0.7),
            ambient: 0.2,
        };
        let camera = Camera::looking_at(Vec3::new(0.0, 9.0, 16.0), Vec3::ZERO, Vec3::Y);
        let extract = WorldExtract::new(camera, light, [0.1, 0.2, 0.3, 1.0]);
        let jobs = JobSystem::new(1).unwrap();
        let first = extract.extract(0, &world, &jobs);
        Self {
            world,
            one,
            jobs,
            renderer: meshes(gpu),
            items: SeenItems::default(),
            objects: GpuObjects::default(),
            tick: 0,
            earlier: first.clone(),
            later: first,
            extract,
        }
    }

    /// A tick: what drifts moves, and the picture of the world is taken.
    fn tick(&mut self) {
        self.tick += 1;
        self.world.advance_tick();
        self.world
            .for_each::<(&mut WorldMatrix, &Drifts)>(|_, (matrix, _)| {
                matrix.0.w_axis.x += 0.02;
            })
            .unwrap();
        self.extract.camera.position.x += 0.01;
        let now = self.extract.extract(self.tick, &self.world, &self.jobs);
        self.earlier = std::mem::replace(&mut self.later, now);
    }

    /// The frame half way between the last two pictures, and that of all its items at once.
    fn frame(&mut self, gpu: &Gpu) -> [Vec<u8>; 2] {
        let mut s = Snapshot::interpolate(&self.earlier, &self.later, 0.5);
        s.stack
            .item_layers
            .clone_from(&self.later.stack.item_layers);
        let usage = TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC;
        let format = TextureFormat::Rgba8UnormSrgb;
        let target = gpu
            .create_texture("rest", SIZE.0, SIZE.1, format, usage)
            .unwrap();
        let of = (&mut self.renderer, &self.objects);
        self.items.fill(gpu, of, &s, SIZE);
        let of = (&mut self.renderer, &self.objects);
        draw_mapped(gpu, of, &target, (&s, &self.items), &[]).unwrap();
        let few = gpu.read_texture(&target).unwrap();
        let mut whole = meshes(gpu);
        whole.set_sun_shadow(self.renderer.sun_shadow());
        let all = SeenItems::of(&s.draw_items(), &s.stack.item_layers);
        draw_mapped(gpu, (&mut whole, &self.objects), &target, (&s, &all), &[]).unwrap();
        assert!(gpu.take_errors().is_empty(), "GPU validation must be clean");
        [few, gpu.read_texture(&target).unwrap()]
    }

    /// `n` ticks with a frame after each, every one the picture of all the items.
    fn run(&mut self, gpu: &Gpu, n: u32) {
        for frame in 0..n {
            self.tick();
            let [few, all] = self.frame(gpu);
            let differ = few.chunks(4).zip(all.chunks(4)).filter(|(a, b)| a != b);
            let differ = differ.count();
            assert!(differ <= 60, "frame {frame}: {differ} pixels");
        }
    }

    fn sent(&self) -> usize {
        self.renderer.last_writes().instances
    }
}

#[test]
fn what_rests_is_sent_once_however_the_camera_moves() {
    let Some(gpu) = gpu() else { return };
    let mut rest = Rest::new(&gpu, 3000);
    rest.renderer.set_sun_shadow(Some(SunShadow {
        resolution: 512,
        distance: 40.0,
        ..SunShadow::default()
    }));
    rest.run(&gpu, 4);
    assert!(rest.sent() > 800, "not at once: {}", rest.sent());
    rest.run(&gpu, 8);
    let moving = rest.items.len();
    assert!((1..=300).contains(&moving), "only what drifts: {moving}");
    assert!(rest.sent() < 500, "{} sent", rest.sent());
    // One of them moves: all are drawn as the frame has them, and rest again after.
    rest.tick();
    let matrix = rest.world.get_mut::<WorldMatrix>(rest.one);
    matrix.unwrap().0.w_axis = Vec3::new(0.0, 3.0, 4.0).extend(1.0);
    rest.run(&gpu, 1);
    assert!(rest.items.len() > 300, "the chunk was written");
    rest.run(&gpu, 12);
    assert!(rest.items.len() <= 300, "it rests again");
    // Gone, they are not drawn.
    rest.tick();
    assert!(rest.world.despawn(rest.one));
    rest.run(&gpu, 12);
    assert!(rest.items.len() <= 300);
}

#[test]
fn what_rests_is_given_again_to_a_renderer_that_lost_it() {
    let Some(gpu) = gpu() else { return };
    let mut rest = Rest::new(&gpu, 3000);
    rest.run(&gpu, 12);
    let moving = rest.items.len();
    assert!(moving <= 300);
    rest.renderer = meshes(&gpu);
    rest.run(&gpu, 2);
    assert!(rest.items.len() <= 300);
    // An object of theirs goes: the items that use it are left out as before.
    let mesh = |id| (id, MeshData::cuboid([0.5; 3]));
    let mut objects = GpuObjects::default();
    let mut renderer = Renderer::new(&gpu, TextureFormat::Rgba8UnormSrgb).unwrap();
    let both = Uploads {
        meshes: vec![mesh(0), mesh(1)],
        ..Uploads::default()
    };
    objects.apply(&gpu, &mut renderer, &both).unwrap();
    let s = rest.later.clone();
    let mut items = SeenItems::default();
    for _ in 0..12 {
        items.fill(&gpu, (&mut renderer, &objects), &s, SIZE);
    }
    assert_eq!(items.len(), 0, "all of it rests");
    let mut gone = Uploads::default();
    gone.gone.meshes.insert(0);
    objects.apply(&gpu, &mut renderer, &gone).unwrap();
    items.fill(&gpu, (&mut renderer, &objects), &s, SIZE);
    assert!(items.len() > 100 && items.items().iter().all(|i| i.mesh == 1));
}

#[test]
fn what_rests_keeps_its_layers() {
    let Some(gpu) = gpu() else { return };
    let mut rest = Rest::new(&gpu, 1200);
    let mut layered = |odd: u32| {
        for _ in 0..12 {
            rest.tick();
            rest.later.stack.base_layers = 0b01;
            let n = rest.later.item_count();
            rest.later.stack.item_layers = (0..n)
                .map(|i| if i % 3 == 0 { odd } else { 0b01 })
                .collect();
            let [few, all] = rest.frame(&gpu);
            let differ = few.chunks(4).zip(all.chunks(4)).filter(|(a, b)| a != b);
            assert!(differ.count() <= 60, "layer {odd}");
        }
        assert!(rest.items.len() <= 120);
        rest.renderer.last_stats().instances
    };
    let (some, all) = (layered(0b10), layered(0b01));
    assert!(some * 5 < all * 4, "{some} of {all}");
}
