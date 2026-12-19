//! Decoded pixels live in CPU memory only until the first upload (audit AT-08): a host uploads
//! a scene's textures, releases them, and the library keeps the size, the colour space and the
//! sampler; the loader reads the pixels again from the project when a host needs them (a lost
//! device), under the same content-hash names.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use atlas_render::{NullRenderer, RenderBackend};
use atlas_rhi::TextureFormat;

use crate::loader::ModelLoader;
use crate::meshes::MeshLibrary;

static COUNTER: AtomicU32 = AtomicU32::new(0);

/// A project folder of its own with two pictures, deleted when dropped.
struct Project(PathBuf);

impl Project {
    fn new() -> Self {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "atlas-scene-render-pixels-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("tex")).unwrap();
        for (name, side) in [("tex/a.png", 4_u32), ("tex/b.png", 8)] {
            let rgba = [90_u8, 120, 200, 255].repeat((side * side) as usize);
            let png = atlas_image::encode_png(side, side, &rgba).unwrap();
            std::fs::write(dir.join(name), png).unwrap();
        }
        Self(dir)
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn decoded_pixels_dropped_after_upload() {
    let project = Project::new();
    let mut loader = ModelLoader::default();
    loader.set_root(&project.0);
    let mut library = MeshLibrary::default();
    let names: Vec<String> = ["tex/a.png", "tex/b.png"]
        .iter()
        .map(|path| loader.texture(&mut library, path).unwrap())
        .collect();
    assert_eq!(
        library.pixel_bytes(),
        (16 + 64) * 4,
        "both pictures decoded"
    );

    // The host uploads each texture once and releases its pixels.
    let mut gpu = NullRenderer::new(TextureFormat::Rgba8UnormSrgb);
    for name in &names {
        let t = library.texture(name).unwrap();
        gpu.add_texture(t.width, t.height, &t.rgba, t.srgb).unwrap();
        assert!(library.release_pixels(name));
    }
    assert_eq!(
        library.pixel_bytes(),
        0,
        "no decoded pixels after the upload"
    );
    let kept = library.texture(&names[1]).unwrap();
    assert_eq!((kept.width, kept.height, kept.srgb), (8, 8, true));
    assert!(!kept.has_pixels());
    assert!(!library.release_pixels(&names[1]), "released once");

    // Loading again does not decode again; restoring does, under the same name.
    assert_eq!(loader.texture(&mut library, "tex/b.png").unwrap(), names[1]);
    assert_eq!(library.pixel_bytes(), 0);
    assert_eq!(loader.restore(&mut library, "tex/b.png").unwrap(), names[1]);
    assert_eq!(library.pixel_bytes(), 64 * 4);
    assert_eq!(
        &library.texture(&names[1]).unwrap().rgba[..4],
        &[90, 120, 200, 255]
    );
}
