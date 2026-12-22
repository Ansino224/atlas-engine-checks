//! The window path's upload (L-scene-render-06): each texture is drawn with its own sampler and
//! the presenter keeps no CPU copy once the GPU has it. GPU tests skip with a message when there
//! is no adapter.

#![cfg_attr(
    feature = "project",
    expect(clippy::unwrap_used, reason = "a test may unwrap")
)]

use atlas_render::{MeshData, Renderer};
use atlas_rhi::{AddressMode, FilterMode, Gpu, SamplerDesc, TextureFormat};
use atlas_scene_render::TextureData;

use crate::window::GpuPresenter;

fn picture(sampler: SamplerDesc) -> TextureData {
    TextureData {
        width: 2,
        height: 2,
        rgba: vec![255; 16],
        srgb: true,
        sampler,
    }
}

#[test]
fn runtime_window_uploads_with_the_texture_sampler() {
    let gpu = match Gpu::shared_headless() {
        Ok(gpu) => gpu,
        Err(e) => {
            eprintln!("skipping GPU test: {e}");
            return;
        }
    };
    let pixelated = SamplerDesc::new(FilterMode::Nearest, AddressMode::Clamp);
    let mirrored = SamplerDesc::new(FilterMode::Linear, AddressMode::Mirror);
    let textures = vec![
        picture(pixelated),
        picture(mirrored),
        picture(pixelated),
        picture(SamplerDesc::default()),
    ];
    let mut presenter = GpuPresenter::new(
        vec![MeshData::cuboid([0.5; 3])],
        (textures, Vec::new()),
        None,
    );
    let mut renderer = Renderer::new(&gpu, TextureFormat::Rgba8Unorm).unwrap();
    let shared = renderer.sampler_count();
    presenter.upload(&gpu, &mut renderer).unwrap();
    // The two samplers that are not the default are made (two pictures share one); the
    // default one may already be there.
    assert!(
        renderer.sampler_count() >= shared + 2,
        "{shared} -> {}",
        renderer.sampler_count()
    );
    assert!(renderer.sampler_count() <= shared + 3);
    assert_eq!(renderer.texture_size(3).map(|s| (s.0, s.1)), Some((2, 2)));
    assert_eq!(presenter.texture_bytes(), 0, "no CPU copy after the upload");
}

/// LOGO-3: a game window with no icon of its own shows the engine's app icon (LOGO-2); a
/// project's own icon wins.
#[test]
fn project_icon_wins_in_its_game_window() {
    use atlas_platform::{IconPicture, WindowConfig, WindowIcon};
    let filled = crate::window::game_window(&WindowConfig::default());
    let icon = filled
        .icon
        .expect("a game window without an icon gets the app icon");
    for (picture, side) in [(&icon.small, 32), (&icon.large, 256)] {
        let drawn = atlas_image::brand::app_icon(side).unwrap();
        assert_eq!(picture.side(), side);
        assert!(picture.rgba() == drawn.rgba(), "the app icon at {side}");
    }
    let own = WindowIcon {
        small: IconPicture::new(32, vec![3; 32 * 32 * 4]).unwrap(),
        large: IconPicture::new(256, vec![4; 256 * 256 * 4]).unwrap(),
    };
    let window = WindowConfig {
        title: "demo".to_owned(),
        icon: Some(own.clone()),
        ..WindowConfig::default()
    }
    .hidden();
    let kept = crate::window::game_window(&window);
    assert_eq!(kept.icon, Some(own), "the project's own icon wins");
    assert_eq!(kept.title, "demo");
    assert!(!kept.visible && !kept.taskbar, "the rest is as given");
}

/// A stand-in window that writes `shown` in a shared log.
struct FakeWindow(std::rc::Rc<std::cell::RefCell<Vec<&'static str>>>);

impl crate::window::Show for FakeWindow {
    fn show(&self) {
        self.0.borrow_mut().push("shown");
    }
}

/// L-runtime-58 (owner, 2026-12-06): a game window was shown when made and stayed empty about
/// 1.2 s while the device and the renderer started. It now opens hidden (the game shows it) and
/// is shown once, right after its first presented picture; frames that drew nothing leave it
/// hidden. A window of an automated run stays hidden: `atlas-platform` shows only a window meant
/// to be shown.
#[test]
fn a_game_window_is_shown_after_its_first_presented_picture() {
    use std::cell::RefCell;
    use std::rc::Rc;

    use atlas_platform::WindowConfig;

    use crate::window::Reveal;

    let game = crate::window::game_window(&WindowConfig::default());
    assert!(
        game.visible && game.shown_by_app,
        "opened hidden, shown by the game"
    );
    let hidden = crate::window::game_window(&WindowConfig::default().hidden());
    assert!(
        !hidden.visible,
        "an automated run's window is never meant to show"
    );
    let log = Rc::new(RefCell::new(Vec::new()));
    let mut reveal = Reveal::waiting(FakeWindow(Rc::clone(&log)));
    for presented in [false, false, true, true] {
        log.borrow_mut().push(if presented {
            "presented"
        } else {
            "nothing drawn"
        });
        reveal.after(presented);
    }
    assert_eq!(
        *log.borrow(),
        [
            "nothing drawn",
            "nothing drawn",
            "presented",
            "shown",
            "presented"
        ]
    );
    // The presenter tells it after every frame, whichever layer drew the picture.
    let code = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/window.rs"),
    )
    .unwrap();
    let present = code.split("fn present(").nth(1).unwrap_or("");
    let body = present.split("\n    }\n").next().unwrap_or("");
    assert!(body.contains("self.reveal.after(drawn)"), "{body}");
}

/// Ends a view run at its first poll, after its set-up and before its first frame.
#[cfg(feature = "project")]
struct AtFirstPoll {
    heart: std::sync::Arc<crate::watchdog::Heartbeat>,
    seen: std::sync::mpsc::Sender<(bool, String)>,
}

#[cfg(feature = "project")]
impl crate::FrameChannel for AtFirstPoll {
    fn send(&mut self, _: crate::view_channel::FrameHeader, _: Vec<u8>) -> atlas_core::Result<()> {
        Ok(())
    }

    fn poll(&mut self) -> Option<crate::view_channel::ViewMessage> {
        let place = (self.heart.working(), self.heart.place());
        self.seen.send(place).unwrap();
        Some(crate::view_channel::ViewMessage::Closed)
    }
}

/// The set-up of a view is work the watchdog waits longer for, until the first frame.
#[cfg(feature = "project")]
#[test]
fn the_set_up_of_a_view_is_known_work() {
    let folder = std::env::temp_dir().join(format!("atlas-runtime-view-{}", std::process::id()));
    std::fs::create_dir_all(folder.join("scenes")).unwrap();
    let write = |file: &str, text: &str| std::fs::write(folder.join(file), text).unwrap();
    write(
        "project.atl",
        "//! atlas project 1\n{ name: \"demo\", engine_api: \"0.1..0.2\", trust: \"full\", \
         entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n",
    );
    write(
        "settings.atl",
        "//! atlas settings 1
{}",
    );
    write(
        "scenes/main.atl",
        "//! atlas scene 1\n{ entities: [ { id: \"ent_alpha1\" } ] }\n",
    );
    let mut run = crate::project::run_project(&folder, |_| {}).unwrap();
    let heart = std::sync::Arc::new(crate::watchdog::Heartbeat::new(Vec::new()));
    run.heart = Some(std::sync::Arc::clone(&heart));
    let (seen, places) = std::sync::mpsc::channel();
    let channel = Box::new(AtFirstPoll {
        heart: std::sync::Arc::clone(&heart),
        seen,
    });
    let result = crate::run_project_view(run, channel, crate::ViewOptions::default(), None);
    let _ = std::fs::remove_dir_all(&folder);
    if let Err(e) = result {
        eprintln!("skipping GPU test: {e}");
        assert_eq!(heart.place(), "runtime.set-up at tick 0");
        return;
    }
    let first = places.recv().unwrap();
    assert_eq!(first, (true, "runtime.set-up at tick 0".to_owned()));
}
