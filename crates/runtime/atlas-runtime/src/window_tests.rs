//! The window path's upload (L-scene-render-06): each texture is drawn with its own sampler and
//! the presenter keeps no CPU copy once the GPU has it. GPU tests skip with a message when there
//! is no adapter.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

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
