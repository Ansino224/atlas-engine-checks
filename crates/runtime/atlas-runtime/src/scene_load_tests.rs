//! Models and pictures of the entities made in a run loaded on a worker (BL-1, content-delivery
//! design 19): the tick never waits for a file, the state hash is that of a run that waits, a
//! model appears whole in one frame and the uploads of a frame stay in their budget, a load that
//! fails warns once and the run goes on, and a run with nothing to load starts no thread.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use atlas_ecs::Entity;
use atlas_scene::{LocalTransform, Look, Mesh};
use atlas_scene_render::Shape;

use crate::project::{run_project, ProjectRun};
use crate::Drawable;

/// Waiting for something that must happen (a load to end): only a guard against a hang.
const HANG: Duration = Duration::from_mins(5);

/// A temporary project folder whose scene has only a camera, removed on drop.
pub(crate) struct Folder(PathBuf);

impl Folder {
    pub(crate) fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("atlas-runtime-loads-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        std::fs::write(
            dir.join("project.atl"),
            "//! atlas project 1\n{ name: \"loads\", engine_api: \"0.1..0.2\", trust: \"full\", \
             entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n",
        )
        .unwrap();
        std::fs::write(dir.join("settings.atl"), "//! atlas settings 1\n{}\n").unwrap();
        std::fs::write(
            dir.join("scenes/main.atl"),
            "//! atlas scene 1\n{ entities: [ \
             { id: \"ent_camera\", transform: { position: [0.0, 1.0, 4.0] }, Camera: { priority: 1, fov_y: 60.0, near: 0.1, far: 100.0, ortho_height: 0.0 } } ] }\n",
        )
        .unwrap();
        Self(dir)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The pixels of picture `index` of a fixture: one colour, or a pattern that does not compress
/// (what a photograph costs to decode).
fn pixels(side: u32, index: u8, noise: bool) -> Vec<u8> {
    let mut state = 0x9E37_79B9_u32 ^ u32::from(index);
    let mut out = Vec::with_capacity((side * side * 4) as usize);
    for _ in 0..side * side {
        let texel = if noise {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state.to_le_bytes()
        } else {
            [40 * index, 0, 255 - 40 * index, 255]
        };
        out.extend_from_slice(&[texel[0], texel[1], texel[2], 255]);
    }
    out
}

/// An RGB PNG of `side` by `side` texels (the alpha of `rgba` is dropped), in stored deflate
/// blocks: three bytes a texel keep a picture of 2048 by 2048 under the 16 MiB a file may have,
/// where `atlas_image::encode_png` writes four.
fn rgb_png(side: u32, rgba: &[u8]) -> Vec<u8> {
    use atlas_image::inflate::{adler32, crc32};
    let mut raw = Vec::new();
    for row in rgba.chunks_exact(side as usize * 4) {
        raw.push(0);
        raw.extend(row.chunks_exact(4).flat_map(|t| [t[0], t[1], t[2]]));
    }
    let mut zlib = vec![0x78, 0x01];
    let blocks = raw.chunks(0xFFFF).collect::<Vec<_>>();
    for (i, block) in blocks.iter().enumerate() {
        zlib.push(u8::from(i + 1 == blocks.len()));
        let len = u16::try_from(block.len()).unwrap();
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(block);
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |kind: &[u8], data: &[u8]| {
        out.extend_from_slice(&u32::try_from(data.len()).unwrap().to_be_bytes());
        let body = [kind, data].concat();
        out.extend_from_slice(&body);
        out.extend_from_slice(&crc32(&body).to_be_bytes());
    };
    let edge = side.to_be_bytes();
    chunk(b"IHDR", &[&edge[..], &edge[..], &[8, 2, 0, 0, 0]].concat());
    chunk(b"IDAT", &zlib);
    chunk(b"IEND", &[]);
    out
}

/// Writes `assets/<name>.gltf` with its buffer `assets/<name>.bin` and its four pictures: two
/// parts of `triangles` triangles each, the first with a material of pictures 0 and 1, the
/// second of pictures 2 and 3, each picture `side` texels square.
pub(crate) fn write_model(dir: &Path, name: &str, side: u32, triangles: usize, noise: bool) {
    let corners = triangles * 3;
    let mut buf = Vec::new();
    for i in 0..corners {
        let (t, c) = (i / 3, i % 3);
        let x = (t % 100) as f32 / 100.0 - 0.5 + if c == 1 { 0.2 } else { 0.0 };
        let y = (t / 100 % 100) as f32 / 100.0 - 0.5 + if c == 2 { 0.2 } else { 0.0 };
        for v in [x, y, 0.0_f32] {
            buf.extend_from_slice(&v.to_le_bytes());
        }
    }
    for i in 0..corners {
        for v in [(i % 2) as f32, ((i / 2) % 2) as f32] {
            buf.extend_from_slice(&v.to_le_bytes());
        }
    }
    for i in 0..corners {
        buf.extend_from_slice(&u32::try_from(i).unwrap().to_le_bytes());
    }
    let (positions, uvs, indices) = (corners * 12, corners * 8, corners * 4);
    std::fs::write(dir.join(format!("assets/{name}.bin")), &buf).unwrap();
    for index in 0..4_u8 {
        let png = rgb_png(side, &pixels(side, index, noise));
        std::fs::write(dir.join(format!("assets/{name}{index}.png")), png).unwrap();
    }
    let gltf = format!(
        r#"{{
  "asset": {{ "version": "2.0" }},
  "buffers": [{{ "byteLength": {len}, "uri": "{name}.bin" }}],
  "bufferViews": [
    {{ "buffer": 0, "byteOffset": 0, "byteLength": {positions} }},
    {{ "buffer": 0, "byteOffset": {positions}, "byteLength": {uvs} }},
    {{ "buffer": 0, "byteOffset": {at_indices}, "byteLength": {indices} }}
  ],
  "accessors": [
    {{ "bufferView": 0, "componentType": 5126, "count": {corners}, "type": "VEC3", "min": [-1, -1, 0], "max": [1, 1, 0] }},
    {{ "bufferView": 1, "componentType": 5126, "count": {corners}, "type": "VEC2" }},
    {{ "bufferView": 2, "componentType": 5125, "count": {corners}, "type": "SCALAR" }}
  ],
  "images": [{{ "uri": "{name}0.png" }}, {{ "uri": "{name}1.png" }}, {{ "uri": "{name}2.png" }}, {{ "uri": "{name}3.png" }}],
  "textures": [{{ "source": 0 }}, {{ "source": 1 }}, {{ "source": 2 }}, {{ "source": 3 }}],
  "materials": [
    {{ "name": "A", "pbrMetallicRoughness": {{ "baseColorTexture": {{ "index": 0 }}, "metallicRoughnessTexture": {{ "index": 1 }} }} }},
    {{ "name": "B", "normalTexture": {{ "index": 3 }}, "pbrMetallicRoughness": {{ "baseColorTexture": {{ "index": 2 }} }} }}
  ],
  "meshes": [{{ "name": "Body", "primitives": [
    {{ "attributes": {{ "POSITION": 0, "TEXCOORD_0": 1 }}, "indices": 2, "material": 0 }},
    {{ "attributes": {{ "POSITION": 0, "TEXCOORD_0": 1 }}, "indices": 2, "material": 1 }}
  ] }}],
  "nodes": [{{ "mesh": 0 }}],
  "scenes": [{{ "nodes": [0] }}],
  "scene": 0
}}"#,
        len = buf.len(),
        at_indices = positions + uvs,
    );
    std::fs::write(dir.join(format!("assets/{name}.gltf")), gltf).unwrap();
}

/// A run of `folder` that loads in the background.
fn background(folder: &Folder) -> ProjectRun {
    run_project(folder.path(), |_| {})
        .unwrap()
        .loading_in_background()
}

fn mesh(path: &str) -> Mesh {
    Mesh {
        path: path.to_owned(),
        ..Mesh::default()
    }
}

pub(crate) fn make(run: &mut ProjectRun, path: &str) -> Entity {
    let place = LocalTransform::default();
    run.host.sim_mut().world.spawn((place, mesh(path))).unwrap()
}

/// The shapes of `entity`'s parts.
pub(crate) fn shapes(run: &ProjectRun, entity: Entity) -> Vec<Shape> {
    let world = &run.host().sim().world;
    let parts = world.get::<Drawable>(entity).map(|d| d.0.clone());
    let table = run.draw_table();
    parts
        .unwrap_or_default()
        .iter()
        .filter_map(|p| table.shape(p.mesh).cloned())
        .collect()
}

pub(crate) fn models(shapes: &[Shape]) -> usize {
    shapes
        .iter()
        .filter(|s| matches!(s, Shape::Model { .. }))
        .count()
}

/// Steps `run` until nothing loads (with a guard against a hang); returns the ticks it took.
pub(crate) fn settle(run: &mut ProjectRun) -> usize {
    let start = Instant::now();
    let mut ticks = 0;
    while run.loading() != (0, 0) {
        assert!(start.elapsed() < HANG, "the loads never ended");
        run.step().unwrap();
        ticks += 1;
        std::thread::yield_now();
    }
    ticks
}

#[test]
fn a_run_with_nothing_to_load_starts_no_thread() {
    let folder = Folder::new();
    let mut run = background(&folder);
    let look = Look {
        r: 1.0,
        g: 1.0,
        b: 1.0,
        sx: 1.0,
        sy: 1.0,
        sz: 1.0,
        shape: "sphere".to_owned(),
    };
    let ball = run
        .host
        .sim_mut()
        .world
        .spawn((LocalTransform::default(), look))
        .unwrap();
    run.step().unwrap();
    assert_eq!(shapes(&run, ball), [Shape::Sphere], "drawn at once");
    assert_eq!(run.meshes.load_threads(), 0);
    assert_eq!(run.loading(), (0, 0));
}

#[test]
fn a_failed_load_warns_once_and_the_run_goes_on() {
    let folder = Folder::new();
    let mut run = background(&folder);
    let made: Vec<Entity> = (0..3).map(|_| make(&mut run, "assets/none.gltf")).collect();
    run.step().unwrap();
    settle(&mut run);
    for _ in 0..3 {
        run.step().unwrap();
    }
    let lines = run.diagnostic_lines().unwrap();
    let warned: Vec<&String> = lines
        .iter()
        .filter(|l| l.contains("assets/none.gltf"))
        .collect();
    assert_eq!(warned.len(), 1, "{lines:?}");
    assert!(warned[0].contains("warning") && warned[0].contains("ATL-"));
    for entity in made {
        assert_eq!(shapes(&run, entity), [Shape::Cuboid], "the marker stays");
    }
}

/// L-runtime-70: a run whose entities name one model after another holds what it draws and the
/// bytes that stay, not every model it ever drew.
#[test]
fn a_run_lets_go_of_models_nothing_draws() {
    let folder = Folder::new();
    for n in 0..6 {
        write_model(folder.path(), &format!("body{n}"), 8, 1 + n, false);
    }
    let mut run = background(&folder);
    run.meshes.keep_unused(0);
    let held = |run: &ProjectRun| run.meshes.model_names();
    let stays = make(&mut run, "assets/body0.gltf");
    run.step().unwrap();
    settle(&mut run);
    let first = held(&run);
    for n in 1..6 {
        let entity = make(&mut run, &format!("assets/body{n}.gltf"));
        run.step().unwrap();
        settle(&mut run);
        assert_eq!(models(&shapes(&run, entity)), 2);
        assert_eq!(held(&run).len(), 2, "body {n}");
        run.host.sim_mut().world.despawn(entity);
        run.step().unwrap();
        assert_eq!(held(&run), first, "body {n} went with its entity");
    }
    assert_eq!(models(&shapes(&run, stays)), 2, "what is drawn stays");
    // Within the bytes that stay a model is there for the next entity at once.
    run.meshes.keep_unused(usize::MAX);
    for _ in 0..2 {
        let entity = make(&mut run, "assets/body1.gltf");
        run.step().unwrap();
        settle(&mut run);
        run.host.sim_mut().world.despawn(entity);
        run.step().unwrap();
        assert_eq!(held(&run).len(), 2);
    }
    let entity = make(&mut run, "assets/body1.gltf");
    run.step().unwrap();
    assert_eq!(
        models(&shapes(&run, entity)),
        2,
        "in the pass after its tick"
    );
}

#[test]
fn a_model_appears_whole_in_one_frame() {
    let folder = Folder::new();
    // Four pictures of 1024 by 1024 (5.3 MiB each with mips): one a frame within 8 MiB.
    write_model(folder.path(), "body", 1024, 64, false);
    let mut run = background(&folder);
    let changes = run.meshes.follow();
    let entity = make(&mut run, "assets/body.gltf");
    let (mut seen, mut frames, mut staged_frames) = (Vec::new(), 0, 0);
    let start = Instant::now();
    loop {
        assert!(start.elapsed() < HANG, "the model never came");
        run.step().unwrap();
        frames += 1;
        let uploads = changes.take();
        let drawn = models(&shapes(&run, entity));
        assert!(drawn == 0 || drawn == 2, "half a model: {drawn} parts");
        let one = uploads.textures.len() + uploads.meshes.len() <= 1;
        assert!(uploads.bytes() <= 8 << 20 || one, "{}", uploads.bytes());
        staged_frames += usize::from(drawn == 0 && !uploads.textures.is_empty());
        seen.push(drawn);
        if drawn == 2 {
            break;
        }
        std::thread::yield_now();
    }
    assert_eq!(seen[0], 0, "the tick that made it does not wait");
    assert!(
        staged_frames >= 3,
        "the pictures came over frames: {staged_frames}"
    );
    // Every texture the parts use is on the table, so the renderer has them all.
    let table = run.draw_table();
    let world = &run.host().sim().world;
    for part in &world.get::<Drawable>(entity).unwrap().0 {
        assert!(part.texture.is_none_or(|t| table.texture(t).is_some()));
    }
    assert!(frames >= 4);
    assert_eq!(run.loading(), (0, 0));
}

/// Runs of the products of a pack, made as they are asked for: the reads of models can be held.
#[cfg(feature = "audio")]
pub(crate) mod packed {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Condvar, Mutex};
    use std::time::{Duration, Instant};

    use super::{make, models, settle, shapes, write_model, Folder, HANG};
    use crate::content::{ContentSource, FolderSource, ReadSeek, Writes};
    use crate::project::{run_source, ProjectRun};

    /// The products of a pack made from a project folder as they are asked for, the reads of the
    /// models held until [`Gate::open`].
    struct Pack {
        files: FolderSource,
        root: PathBuf,
        gate: Arc<Gate>,
    }

    /// Holds the reads of models until it opens; a read that waited out its guard is noted.
    #[derive(Default)]
    pub(crate) struct Gate {
        open: Mutex<bool>,
        opened: Condvar,
        timed_out: AtomicBool,
    }

    impl Gate {
        pub(crate) fn shut() -> Arc<Self> {
            Arc::new(Self::default())
        }

        pub(crate) fn opened() -> Arc<Self> {
            let gate = Self::shut();
            gate.open();
            gate
        }

        pub(crate) fn open(&self) {
            *self.open.lock().unwrap() = true;
            self.opened.notify_all();
        }

        /// Whether a read waited out its guard (a read made where it must not wait).
        #[cfg(feature = "window")]
        pub(crate) fn timed_out(&self) -> bool {
            self.timed_out.load(Ordering::Relaxed)
        }

        /// Waits until open, a minute at most (a read made on the tick would hold the test).
        fn pass(&self) {
            let open = self.open.lock().unwrap();
            let (open, wait) = self
                .opened
                .wait_timeout_while(open, Duration::from_mins(1), |open| !*open)
                .unwrap();
            if wait.timed_out() && !*open {
                self.timed_out.store(true, Ordering::Relaxed);
            }
        }
    }

    impl ContentSource for Pack {
        fn name(&self) -> String {
            "pack".to_owned()
        }

        fn describe(&self, path: &str) -> String {
            format!("pack:{path}")
        }

        fn read(&self, path: &str) -> std::io::Result<Vec<u8>> {
            let kinds = [
                (".model", atlas_assets::EntryKind::Model),
                (".picture", atlas_assets::EntryKind::Picture),
            ];
            let Some((source, kind)) = kinds
                .iter()
                .find_map(|(end, kind)| Some((path.strip_suffix(end)?, *kind)))
            else {
                return self.files.read(path);
            };
            if kind == atlas_assets::EntryKind::Model {
                self.gate.pass();
            }
            let files = atlas_assets::Project::open(&self.root).map_err(std::io::Error::other)?;
            let source = atlas_assets::ProjectPath::new(source).map_err(std::io::Error::other)?;
            let set = atlas_import::ImporterSet::standard();
            let cooked = atlas_scene_render::product::cook_product(&files, &set, &source, kind);
            cooked
                .map_err(std::io::Error::other)?
                .ok_or_else(|| std::io::ErrorKind::NotFound.into())
        }

        fn size(&self, path: &str) -> std::io::Result<u64> {
            Ok(self.read(path)?.len() as u64)
        }

        fn open(&self, path: &str) -> std::io::Result<Box<dyn ReadSeek>> {
            Ok(Box::new(std::io::Cursor::new(self.read(path)?)))
        }

        fn files_under(&self, folder: &str) -> std::io::Result<Vec<String>> {
            self.files.files_under(folder)
        }

        fn folder(&self) -> Option<&Path> {
            None
        }

        fn imports(&self) -> Option<crate::Imports> {
            None
        }

        fn run_at(&self) -> Option<(u64, u32)> {
            None
        }

        fn sounds(&self) -> Option<&dyn atlas_import::SoundCache> {
            None
        }
    }

    /// The products of `folder` as a pack, its model reads held by `gate`.
    pub(crate) fn pack(folder: &Folder, gate: &Arc<Gate>) -> Arc<dyn ContentSource> {
        Arc::new(Pack {
            files: FolderSource::new(folder.path()),
            root: folder.path().to_path_buf(),
            gate: Arc::clone(gate),
        })
    }

    /// A run of the products of `folder`, its model reads held by `gate`.
    fn packed(folder: &Folder, gate: &Arc<Gate>) -> ProjectRun {
        let saves = Writes::User(folder.path().join("user"));
        run_source(pack(folder, gate), &saves, |_| {}).unwrap()
    }

    #[test]
    fn a_spawned_model_never_blocks_the_tick() {
        let folder = Folder::new();
        write_model(folder.path(), "body", 16, 8, false);
        let gate = Gate::shut();
        let mut run = packed(&folder, &gate).loading_in_background();
        let entity = make(&mut run, "assets/body.gltf");
        for _ in 0..5 {
            run.step().unwrap();
        }
        assert!(
            !gate.timed_out.load(Ordering::Relaxed),
            "a tick read the model"
        );
        assert_eq!(run.loading(), (1, 1), "still on the worker");
        assert!(
            shapes(&run, entity).is_empty(),
            "a pack shows nothing meanwhile"
        );
        gate.open();
        settle(&mut run);
        assert_eq!(models(&shapes(&run, entity)), 2);
    }

    /// The state of `run` after its last tick.
    fn state(run: &mut ProjectRun) -> String {
        let report = run.report().unwrap().hash.to_string();
        #[cfg(feature = "saves")]
        let report = format!("{report} {}", run.world_hash().unwrap());
        report
    }

    #[test]
    fn the_state_hash_is_the_same_waiting_or_not() {
        let folder = Folder::new();
        write_model(folder.path(), "body", 16, 8, false);
        let gate = Gate::shut();
        let mut late = packed(&folder, &gate).loading_in_background();
        let mut waits = packed(&folder, &Gate::opened());
        let start = Instant::now();
        let mut tick = 0;
        while tick < 12 || late.loading() != (0, 0) {
            assert!(start.elapsed() < HANG, "the load never ended");
            if tick == 2 {
                for run in [&mut late, &mut waits] {
                    make(run, "assets/body.gltf");
                    make(run, "assets/body.gltf");
                }
            }
            if tick == 6 {
                assert_eq!(late.loading(), (1, 2), "the run went on while it loaded");
                gate.open();
            }
            late.step().unwrap();
            waits.step().unwrap();
            assert_eq!(state(&mut late), state(&mut waits), "tick {tick}");
            tick += 1;
        }
        assert!(!gate.timed_out.load(Ordering::Relaxed));
        assert_eq!(waits.loading(), (0, 0));
    }

    /// The fastest tick and frame of spawning a model of 4 MiB with four pictures of 2048 by 2048
    /// on the software adapter, waiting for it (`in place`) or loading it in the background: the
    /// stall of BL-1, measured by hand (`--ignored --nocapture`), from a folder and from a pack.
    #[cfg(any(feature = "window", feature = "capture"))]
    #[test]
    #[ignore = "a measurement of large files; run by hand"]
    fn the_frame_of_a_large_spawn() {
        use crate::project::run_project;
        let Ok(gpu) = atlas_rhi::Gpu::shared_headless_software() else {
            return;
        };
        let gpu = Arc::new(gpu);
        let folder = Folder::new();
        // 4 MiB of buffer: 2 * 3 corners of 24 bytes a triangle.
        write_model(folder.path(), "big", 2048, (4 << 20) / 72, true);
        let mut report = Vec::new();
        for (from, pack) in [("folder", false), ("pack", true)] {
            for (how, later) in [("in place", false), ("background", true)] {
                let mut run = if pack {
                    packed(&folder, &Gate::opened())
                } else {
                    run_project(folder.path(), |_| {}).unwrap()
                };
                if later {
                    run = run.loading_in_background();
                }
                let mut frames = crate::frames::GpuFrames::of(&run, Arc::clone(&gpu)).unwrap();
                let entity = make(&mut run, "assets/big.gltf");
                let (mut worst, mut ticks) = ([Duration::ZERO; 2], 0);
                let begin = Instant::now();
                let mut frame = |run: &mut ProjectRun, worst: &mut [Duration; 2]| {
                    let start = Instant::now();
                    run.step().unwrap();
                    let stepped = start.elapsed();
                    frames.draw(&run.extract(), (256, 256)).unwrap();
                    let drawn = start.elapsed().saturating_sub(stepped);
                    worst[0] = worst[0].max(stepped);
                    worst[1] = worst[1].max(drawn);
                };
                while models(&shapes(&run, entity)) == 0 {
                    frame(&mut run, &mut worst);
                    ticks += 1;
                    assert!(begin.elapsed() < HANG, "{from}, {how}: never came");
                    let lines = run.diagnostic_lines().unwrap();
                    assert!(lines.is_empty(), "{from}, {how}: {lines:?}");
                }
                let came = worst;
                for _ in 0..3 {
                    frame(&mut run, &mut worst);
                }
                let ms = |d: Duration| d.as_secs_f64() * 1000.0;
                let line = format!(
                    "{from}, {how}: worst tick {:.1} ms and draw {:.1} ms until it is drawn ({ticks} frames), {:.1} and {:.1} ms with the 3 frames after",
                    ms(came[0]), ms(came[1]), ms(worst[0]), ms(worst[1])
                );
                eprintln!("{line}"); // api-style: allow(print) the measurement is the output
                report.push(line);
            }
        }
        eprintln!("{}", report.join("\n")); // api-style: allow(print) the measurement is the output
    }
}

#[test]
fn the_fixture_reads_back() {
    let folder = Folder::new();
    write_model(folder.path(), "body", 4, 2, false);
    let bin = std::fs::metadata(folder.path().join("assets/body.bin")).unwrap();
    assert_eq!(bin.len(), 2 * 3 * (12 + 8 + 4));
    let mut run = run_project(folder.path(), |_| {}).unwrap();
    let entity = make(&mut run, "assets/body.gltf");
    run.step().unwrap();
    assert_eq!(models(&shapes(&run, entity)), 2, "in place: at once");
}

/// L-runtime-71: a model that failed is tried again when its file changes (live reload), and the
/// entity made with it is drawn, in a run that loads in place and in one that loads on a worker.
#[cfg(feature = "live-reload")]
#[test]
fn a_failed_model_is_tried_again_when_its_file_changes() {
    for on_worker in [false, true] {
        let folder = Folder::new();
        let mut run = run_project(folder.path(), |_| {}).unwrap();
        if on_worker {
            run = run.loading_in_background();
        }
        let entity = make(&mut run, "assets/body.gltf");
        run.step().unwrap();
        settle(&mut run);
        assert_eq!(shapes(&run, entity), [Shape::Cuboid], "the marker");
        write_model(folder.path(), "body", 16, 8, false);
        assert!(
            run.meshes.uses("assets/body.gltf"),
            "a failed file is watched"
        );
        let world = &mut run.host.sim_mut().world;
        run.meshes.reload("assets/body.gltf", world).unwrap();
        run.step().unwrap();
        settle(&mut run);
        assert_eq!(models(&shapes(&run, entity)), 2, "worker {on_worker}");
    }
}

/// L-runtime-71: a frame that runs several ticks stages the uploads of one frame, not of each
/// tick.
#[test]
fn the_uploads_of_a_frame_of_several_ticks_stay_in_one_budget() {
    let folder = Folder::new();
    // Four pictures of 1024 by 1024 (5.3 MiB each with mips): one a frame within 8 MiB.
    write_model(folder.path(), "body", 1024, 64, false);
    let mut run = background(&folder);
    let changes = run.meshes.follow();
    let entity = make(&mut run, "assets/body.gltf");
    let start = Instant::now();
    loop {
        assert!(start.elapsed() < HANG, "nothing was staged");
        run.step().unwrap();
        if !changes.take().textures.is_empty() {
            break;
        }
        std::thread::yield_now();
    }
    run.begin_frame();
    for _ in 0..3 {
        run.step().unwrap();
    }
    let uploads = changes.take();
    let one = uploads.textures.len() + uploads.meshes.len() <= 1;
    assert!(
        uploads.bytes() <= 8 << 20 || one,
        "one frame's budget: {} bytes",
        uploads.bytes()
    );
    assert_eq!(models(&shapes(&run, entity)), 0, "not yet whole");
}
