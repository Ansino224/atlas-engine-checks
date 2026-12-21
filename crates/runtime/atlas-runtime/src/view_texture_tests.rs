//! View textures (SCP-6): a camera that draws into a named texture, shown by a mesh and by an
//! image of the interface in the same picture; the loops, the unknown names and the sizes
//! refused at load; and the picture, the same at 1 and 4 threads.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use atlas_scene::CameraLayer;

use crate::project::run_project;
use crate::{ProjectRun, Snapshot};

/// A quad two metres wide that faces +Z, its texture upright.
const SCREEN: &[u8] = include_bytes!("../tests/data/screen.gltf");
const NAMES: &str = "{ render: { layer_names: \"one, two\" } }";
/// The main camera, in front of the origin.
const MAIN: &str = "
    { id: \"ent_camera\", transform: { position: [0.0, 0.0, 3.0] }, Camera: { priority: 1, ortho_height: 2.0 } },";
/// A red block on the layer `one`, far from the origin.
#[cfg(feature = "capture")]
const RED: &str = "
    { id: \"ent_redone\", transform: { position: [500.0, 0.0, 0.0] }, Look: { r: 0.9, g: 0.05, b: 0.05, sx: 4.0, sy: 4.0, sz: 1.0 }, RenderLayers: { layers: \"one\" } },";

/// The same block on the default layer.
const RED_DEFAULT: &str = "
    { id: \"ent_redone\", transform: { position: [0.0, 0.0, 0.0] }, Look: { r: 0.9 } },";

struct Folder(PathBuf);

impl Folder {
    fn new(settings: &str, entities: &[&str], map: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("atlas-runtime-views-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for folder in ["scenes", "assets", "ui"] {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
        }
        let write = |name: &str, text: String| std::fs::write(dir.join(name), text).unwrap();
        write(
            "project.atl",
            "//! atlas project 1\n{ name: \"demo\", engine_api: \"0.1..0.2\", trust: \"full\", \
             entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n"
                .to_owned(),
        );
        write(
            "settings.atl",
            format!("//! atlas settings 1\n{settings}\n"),
        );
        write(
            "scenes/main.atl",
            format!(
                "//! atlas scene 1\n{{\n  entities: [\n{}\n  ],\n}}\n",
                entities.concat()
            ),
        );
        write("ui/map.atl", map.to_owned());
        std::fs::write(dir.join("assets/screen.gltf"), SCREEN).unwrap();
        Self(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The screen `id` at `x` that shows `texture`, on the render layers `layers`.
fn screen(id: &str, x: f64, texture: &str, layers: &str) -> String {
    format!(
        "\n    {{ id: \"{id}\", transform: {{ position: [{x:?}, 0.0, 0.0] }}, \
         Mesh: {{ path: \"assets/screen.gltf\", texture: \"{texture}\", color: [] }}, \
         RenderLayers: {{ layers: \"{layers}\" }} }},"
    )
}

/// The camera `id` in front of `x`, two metres tall, with the fields `layer` of its layer.
fn camera(id: &str, x: f64, layer: &str) -> String {
    format!(
        "\n    {{ id: \"{id}\", transform: {{ position: [{x:?}, 0.0, 3.0] }}, \
         Camera: {{ priority: 0, ortho_height: 2.0 }}, CameraLayer: {{ {layer} }} }},"
    )
}

fn load(settings: &str, entities: &[&str], map: &str) -> atlas_core::Result<ProjectRun> {
    let folder = Folder::new(settings, entities, map);
    run_project(&folder.0, |_| {})
}

/// The text of the refusal of a scene.
fn refusal(settings: &str, entities: &[&str], map: &str) -> String {
    load(settings, entities, map).unwrap_err().to_string()
}

/// The map of [`map_scene`]: an image in the top right corner over a panel, with a mark on it,
/// and the same view again cut by the edge of a scrolled list.
#[cfg(feature = "game-ui")]
const MAP: &str = "//! atlas ui 1
{
  name: \"map\",
  reference: [192, 108],
  theme: { base: \"dark\" },
  elements: [
    { kind: \"panel\", key: \"frame\", anchor: { right: 4, top: 4 }, width: 56, height: 56, padding: 4, color: \"#202830\",
      children: [
        { kind: \"image\", key: \"map\", image: \"view:map\", width: 48, height: 48 },
        { kind: \"panel\", key: \"mark\", anchor: { left: 24, top: 24 }, width: 8, height: 8, color: \"#f0e020\" },
      ] },
    { kind: \"scroll\", key: \"cut\", anchor: { left: 4, bottom: 4 }, width: 48, height: 24,
      children: [
        { kind: \"image\", key: \"again\", image: \"view:map\", width: 48, height: 48 },
      ] },
  ],
}
";

#[cfg(feature = "capture")]
mod drawn {
    use std::sync::Arc;

    use atlas_image::Image;

    use super::*;
    use crate::capture::{Capturer, Gpu};

    const SIZE: (u32, u32) = (192, 108);

    fn gpu() -> Option<Arc<Gpu>> {
        match Gpu::shared_headless_software() {
            Ok(gpu) => Some(Arc::new(gpu)),
            Err(e) => {
                eprintln!("skipping the GPU half: {e}"); // api-style: allow(print) a skipped test says so
                None
            }
        }
    }

    fn at(image: &Image, x: u32, y: u32) -> [u8; 3] {
        let i = ((y * image.width() + x) * 4) as usize;
        let p = &image.rgba()[i..i + 3];
        [p[0], p[1], p[2]]
    }

    #[test]
    fn view_texture_is_drawn_before_its_readers() {
        let Some(gpu) = gpu() else { return };
        // The main screen shows `amid`, whose camera sees a screen that shows `zfar`, whose
        // camera sees the red block: by name or by scene id `amid` would come first.
        let entities = [
            MAIN,
            RED,
            &screen("ent_screen1", 0.0, "view:amid", "default"),
            &screen("ent_screen2", 1000.0, "view:zfar", "two"),
            &camera("ent_camaa", 1000.0, "target: \"amid\", layers: \"two\""),
            &camera("ent_cambb", 500.0, "target: \"zfar\", layers: \"one\""),
        ];
        let mut run = load(NAMES, &entities, "").unwrap();
        run.step().unwrap();
        let lines = run.diagnostic_lines().unwrap();
        assert!(lines.is_empty(), "{lines:?}");
        let mut capturer = Capturer::new(&run, gpu).unwrap();
        // The very first picture: nothing was drawn before it.
        let first = capturer.picture(&run, SIZE).unwrap();
        let [r, g, b] = at(&first, 96, 54);
        assert!(r > 60 && r > 3 * g && r > 3 * b, "red: {r} {g} {b}");
        let same = first == capturer.picture(&run, SIZE).unwrap();
        assert!(same, "one more picture of the same tick");
    }

    /// A view that no mesh and no interface image shows costs no texture and no pass.
    #[test]
    fn a_view_nobody_shows_is_not_drawn() {
        use atlas_render::{Renderer, ViewRect};
        use atlas_rhi::{TextureFormat, TextureUsage};

        let Some(gpu) = gpu() else { return };
        let s = super::stepped(&[MAIN, &camera("ent_camaa", 0.0, "target: \"near\"")]);
        let format = TextureFormat::Rgba8UnormSrgb;
        let mut renderer = Renderer::new(&gpu, format).unwrap();
        let usage = TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC;
        let target = gpu.create_texture("test", 64, 32, format, usage).unwrap();
        let mut draw = |shown: &[ViewRect]| {
            crate::frames::draw_scene(&gpu, &mut renderer, &target, (&s, &[]), shown).unwrap();
            renderer.view_size("near")
        };
        assert_eq!(draw(&[]), None);
        let whole = [0, 0, 64, 32];
        let shown = ViewRect {
            name: "near".to_owned(),
            rect: whole,
            clip: whole,
        };
        assert_eq!(draw(&[shown]), Some((256, 256)));
        assert_eq!(draw(&[]), None, "freed when its image goes");
    }

    /// A world seen from the side by the main camera and from above by the camera of the map.
    #[cfg(feature = "game-ui")]
    fn map_scene() -> [&'static str; 1] {
        ["
    { id: \"ent_ground\", transform: { position: [0.0, -0.5, 0.0] }, Look: { r: 0.2, g: 0.6, b: 0.3, sx: 12.0, sy: 1.0, sz: 12.0 } },
    { id: \"ent_block1\", transform: { position: [-3.0, 1.0, -3.0] }, Look: { r: 0.9, g: 0.15, b: 0.1, sx: 2.0, sy: 2.0, sz: 2.0 } },
    { id: \"ent_block2\", transform: { position: [3.0, 0.5, 2.0] }, Look: { r: 0.1, g: 0.2, b: 0.9, sx: 3.0, sy: 1.0, sz: 1.0 } },
    { id: \"ent_skyone\", Environment: {} },
    { id: \"ent_camera\", transform: { position: [0.0, 2.0, 12.0] }, Camera: { priority: 1, ortho_height: 0.0 } },
    { id: \"ent_mapcam\", transform: { position: [0.0, 20.0, 0.0], rotation: [-0.70710678, 0.0, 0.0, 0.70710678] }, Camera: { priority: 0, ortho_height: 12.0 }, CameraLayer: { target: \"map\", view_width: 96, view_height: 96 } },
    { id: \"ent_mapui\", UiScreen: { document: \"ui/map.atl\" } },"]
    }

    #[cfg(feature = "game-ui")]
    #[test]
    fn ui_image_shows_a_view_texture_golden() {
        use atlas_image::{ReferenceSet, Tolerance};

        let Some(gpu) = gpu() else { return };
        let folder = Folder::new("{}", &map_scene(), MAP);
        let picture = |threads: usize| {
            let mut run = run_project(&folder.0, |p| {
                p.threads(threads);
            })
            .unwrap();
            for _ in 0..4 {
                run.step().unwrap();
            }
            let lines = run.diagnostic_lines().unwrap();
            assert!(lines.is_empty(), "{lines:?}");
            let mut capturer = Capturer::new(&run, Arc::clone(&gpu)).unwrap();
            capturer.picture(&run, SIZE).unwrap()
        };
        let one = picture(1);
        let same = one == picture(4);
        assert!(same, "the same picture at 4 threads");
        // The image covers x 136 to 184 and y 8 to 56: 4 pixels a metre, north at the top.
        let red = at(&one, 160 - 12, 32 - 12);
        assert!(red[0] > 200 && red[0] > red[1] + 80, "red block: {red:?}");
        let blue = at(&one, 160 + 12, 32 + 8);
        assert!(blue[2] > 200 && blue[2] > blue[0] + 80, "blue: {blue:?}");
        let mark = at(&one, 160, 32);
        assert!(mark[0] > 200 && mark[1] > 200, "over the image: {mark:?}");
        assert_eq!(at(&one, 134, 6), [0x20, 0x28, 0x30], "its panel");
        // The second image is cut where its scroll ends (y 80 to 104 of 80 to 128).
        let red = at(&one, 16, 92);
        assert!(red[0] > 200 && red[0] > red[1] + 80, "again: {red:?}");
        let below = at(&one, 28, 106);
        let beside = at(&one, 60, 106);
        assert_eq!(below, beside, "nothing of it under the scroll");
        let set = ReferenceSet::from_env(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/reference"));
        let tolerance = Tolerance {
            min_psnr: 50.0,
            min_ssim: 0.999,
        };
        set.check("ui_view_texture", &one, tolerance).unwrap();
    }
}

#[test]
fn camera_reading_its_own_texture_is_refused() {
    let own = [
        MAIN,
        &screen("ent_screen1", 0.0, "view:near", "default"),
        &camera("ent_camaa", 0.0, "target: \"near\""),
    ];
    let shown = refusal("{}", &own, "");
    assert!(shown.contains("ATL-SCENE-0023"), "{shown}");
    assert!(shown.contains("ent_screen1"), "{shown}");
    // Through a second camera: each sees the screen of the other.
    let two = [
        MAIN,
        &screen("ent_screen1", 0.0, "view:amid", "one"),
        &screen("ent_screen2", 9.0, "view:near", "two"),
        &camera("ent_camaa", 0.0, "target: \"near\", layers: \"one\""),
        &camera("ent_cambb", 9.0, "target: \"amid\", layers: \"two\""),
    ];
    let shown = refusal(NAMES, &two, "");
    assert!(shown.contains("ATL-SCENE-0023"), "{shown}");
    assert!(shown.contains("near") && shown.contains("amid"), "{shown}");
    // The camera that does not draw the layer of its screen is no loop.
    let apart = [
        MAIN,
        &screen("ent_screen1", 0.0, "view:near", "one"),
        &camera("ent_camaa", 0.0, "target: \"near\", layers: \"default\""),
    ];
    load(NAMES, &apart, "").unwrap();
}

#[test]
fn missing_view_texture_name_is_a_coded_error() {
    let cam = camera("ent_camaa", 0.0, "target: \"near\", layers: \"one\"");
    let gone = screen("ent_screen1", 0.0, "view:far", "default");
    let shown = refusal(NAMES, &[MAIN, &cam, &gone], "");
    assert!(shown.contains("ATL-SCENE-0024"), "{shown}");
    assert!(
        shown.contains("ent_screen1") && shown.contains("`far`") && shown.contains("near"),
        "{shown}"
    );
    // `window` is not a view texture, and a scene without any camera has none.
    let window = screen("ent_screen1", 0.0, "view:window", "default");
    let shown = refusal(NAMES, &[MAIN, &cam, &window], "");
    assert!(shown.contains("ATL-SCENE-0024"), "{shown}");
    let shown = refusal("{}", &[&gone], "");
    assert!(shown.contains("ATL-SCENE-0024"), "{shown}");
}

#[cfg(feature = "game-ui")]
#[test]
fn an_interface_image_of_an_unknown_view_is_a_coded_error() {
    let ui = "
    { id: \"ent_mapui\", UiScreen: { document: \"ui/map.atl\" } },";
    let shown = refusal("{}", &[MAIN, ui], MAP);
    assert!(shown.contains("ATL-SCENE-0024"), "{shown}");
    assert!(
        shown.contains("ui/map.atl") && shown.contains("frame/map"),
        "{shown}"
    );
}

#[test]
fn the_size_and_the_number_of_view_textures_are_bounded() {
    for fields in [
        "view_width: 0",
        "view_height: 4097",
        "view_width: -3",
        "view_fraction: 1.5",
        "view_fraction: -0.5",
    ] {
        let cam = camera("ent_camaa", 0.0, &format!("target: \"near\", {fields}"));
        let shown = refusal("{}", &[MAIN, &cam], "");
        assert!(shown.contains("ATL-SCENE-0025"), "{fields}: {shown}");
        assert!(shown.contains("ent_camaa"), "{shown}");
    }
    let largest = "target: \"near\", view_width: 4096, view_height: 1";
    load("{}", &[MAIN, &camera("ent_camaa", 0.0, largest)], "").unwrap();
    let many = |count: usize| {
        let of = |n: usize| camera(&format!("ent_cam{n:02}"), 0.0, &format!("target: \"v{n}\""));
        (0..count).map(of).collect::<String>()
    };
    let shown = refusal("{}", &[MAIN, &many(9)], "");
    assert!(shown.contains("ATL-SCENE-0025"), "{shown}");
    // Two cameras into one texture are one texture.
    let shared = camera("ent_shared", 0.0, "target: \"v0\", order: 3");
    load("{}", &[MAIN, &many(8), &shared], "").unwrap();
    // A name is a word.
    for name in ["", "a b", "view:x", "ui/map.png"] {
        let cam = camera("ent_camaa", 0.0, &format!("target: \"{name}\""));
        let shown = refusal("{}", &[MAIN, &cam], "");
        assert!(shown.contains("ATL-SCENE-0022"), "{name}: {shown}");
        assert!(shown.contains("`target`"), "{shown}");
    }
}

/// The snapshot of the first tick of a scene.
fn stepped(entities: &[&str]) -> Snapshot {
    let mut run = load("{}", entities, "").unwrap();
    run.step().unwrap();
    run.extract()
}

#[test]
fn a_loop_made_while_running_fails_the_tick() {
    let apart = [
        MAIN,
        &screen("ent_screen1", 0.0, "view:near", "one"),
        &camera("ent_camaa", 0.0, "target: \"near\", layers: \"default\""),
    ];
    let mut run = load(NAMES, &apart, "").unwrap();
    run.step().unwrap();
    let world = &mut run.host.sim_mut().world;
    let layered = |e: &atlas_ecs::Entity| world.get::<CameraLayer>(*e).is_some();
    let entity = world.iter_entities().find(layered).unwrap();
    world.get_mut::<CameraLayer>(entity).unwrap().layers = "one".to_owned();
    assert!(run.diagnostic_lines().unwrap().is_empty());
    run.step().unwrap();
    let shown = run.diagnostic_lines().unwrap().concat();
    assert!(shown.contains("ATL-SCENE-0023"), "{shown}");
}

#[test]
fn a_view_is_blended_between_two_ticks_and_follows_the_camera_of_its_key() {
    let layer = "target: \"near\", view_fraction: 0.5";
    let over = camera("ent_cambb", 0.0, "target: \"near\", order: 1");
    let entities = [MAIN, &camera("ent_camaa", 0.0, layer), &over];
    let earlier = stepped(&entities);
    let [view] = earlier.stack.views.as_slice() else {
        panic!("one view: {:?}", earlier.stack.views)
    };
    assert_eq!(view.size, atlas_render::ViewSize::Window(0.5));
    assert_eq!(view.texture, None, "no mesh shows it");
    assert_eq!(view.stack.cameras.len(), 1, "the second camera is over it");
    assert!(earlier.stack.cameras.is_empty(), "nothing over the window");
    let mut moved = earlier.clone();
    moved.stack.views[0].camera.position.y = 4.0;
    moved.stack.views[0].stack.cameras[0].camera.position.y = 8.0;
    let between = Snapshot::interpolate(&earlier, &moved, 0.25);
    let view = &between.stack.views[0];
    assert!((view.camera.position.y - 1.0).abs() < 1e-9);
    assert!((view.stack.cameras[0].camera.position.y - 2.0).abs() < 1e-9);
    // Another camera in its place is not blended with it.
    moved.stack.views[0].key += 1;
    let between = Snapshot::interpolate(&earlier, &moved, 0.25);
    assert!((between.stack.views[0].camera.position.y - 4.0).abs() < 1e-9);
}

/// A scene whose only cameras draw into textures still has its default main view.
#[test]
fn a_view_texture_takes_nothing_from_the_window() {
    let plain = stepped(&[RED_DEFAULT]);
    let cam = camera("ent_camaa", 0.0, "target: \"near\"");
    let viewed = stepped(&[RED_DEFAULT, &cam]);
    assert_eq!(viewed.camera, plain.camera);
    assert!(viewed.stack.cameras.is_empty());
    assert_eq!(viewed.stack.views.len(), 1);
}

#[test]
fn the_largest_view_is_the_renderers() {
    let side = i64::from(atlas_render::MAX_VIEW_SIDE);
    assert_eq!(atlas_scene::MAX_VIEW_SIDE, side);
}

#[cfg(all(feature = "game-ui", feature = "live-reload"))]
#[test]
fn a_reloaded_screen_of_an_unknown_view_is_refused_and_the_old_one_stays() {
    let ui = "
    { id: \"ent_mapui\", UiScreen: { document: \"ui/map.atl\" } },";
    let cam = camera("ent_camaa", 0.0, "target: \"map\"");
    let mut run = load("{}", &[MAIN, &cam, ui], MAP).unwrap();
    let parse = |text: &str| atlas_ui_runtime::parse_document("ui/map.atl", text).unwrap();
    let wrong = parse(&MAP.replace("view:map", "view:mop"));
    let shown = crate::game_ui::reload_screen(&mut run, "ui/map.atl", wrong).unwrap_err();
    assert!(shown.to_string().contains("ATL-SCENE-0024"), "{shown}");
    crate::game_ui::reload_screen(&mut run, "ui/map.atl", parse(MAP)).unwrap();
}

/// The entity whose scene id is `id`.
fn entity_of(run: &ProjectRun, id: &str) -> atlas_ecs::Entity {
    let world = &run.host.sim().world;
    let named = |e: &atlas_ecs::Entity| world.get::<crate::SceneId>(*e).is_some_and(|s| s.0 == id);
    world.iter_entities().find(named).unwrap()
}

/// What shows a view texture is what is drawn now: a screen that goes leaves no loop behind,
/// and the copy of a screen made in the run is one.
#[test]
fn the_screens_of_a_view_are_those_drawn_now() {
    let apart = [
        MAIN,
        &screen("ent_screen1", 0.0, "view:near", "one"),
        &camera("ent_camaa", 0.0, "target: \"near\", layers: \"default\""),
    ];
    let mut run = load(NAMES, &apart, "").unwrap();
    run.step().unwrap();
    let first = entity_of(&run, "ent_screen1");
    let drawn = run.host.sim().world.get::<crate::Drawable>(first).cloned();
    run.host.sim_mut().world.despawn(first);
    run.step().unwrap();
    let lines = run.diagnostic_lines().unwrap();
    assert!(lines.is_empty(), "a screen that is gone: {lines:?}");
    // On the default layer, which the camera draws.
    let world = &mut run.host.sim_mut().world;
    let copy = world.spawn((drawn.unwrap(),)).unwrap();
    run.step().unwrap();
    let shown = run.diagnostic_lines().unwrap().concat();
    assert!(shown.contains("ATL-SCENE-0023"), "{shown}");
    assert!(shown.contains("made in the run"), "{shown}");
    // On the layer `one`, which the camera does not draw, it is no loop.
    let layers = atlas_scene::RenderLayers {
        layers: "one".to_owned(),
    };
    run.host.sim_mut().world.insert(copy, layers);
    let before = run.diagnostic_lines().unwrap().len();
    run.step().unwrap();
    assert_eq!(run.diagnostic_lines().unwrap().len(), before);
}
