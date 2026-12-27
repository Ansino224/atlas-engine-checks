//! Shader hot reload: a good source is applied, a bad one is refused with the old pipeline kept,
//! and a file watcher notices edits by content.

use atlas_math::{Transform, Vec3};
use atlas_rhi::{Gpu, Texture, TextureFormat, TextureUsage};

use crate::{Camera, DrawItem, Light, MeshData, Renderer, ShaderWatcher};

const SIZE: u32 = 64;

fn gpu() -> Option<Gpu> {
    let software = std::env::var("ATLAS_TEST_GPU").is_ok_and(|v| v == "software");
    let device = if software {
        Gpu::shared_headless_software()
    } else {
        Gpu::shared_headless()
    };
    match device {
        Ok(gpu) => Some(gpu),
        Err(e) => {
            eprintln!("skipping GPU test: {e}");
            None
        }
    }
}

fn target(gpu: &Gpu) -> Texture {
    gpu.create_texture(
        "target",
        SIZE,
        SIZE,
        TextureFormat::Rgba8Unorm,
        TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
    )
    .unwrap()
}

fn centre_pixel(renderer: &mut Renderer, gpu: &Gpu) -> [u8; 4] {
    let t = target(gpu);
    let camera = Camera::looking_at(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, Vec3::Y);
    let light = Light {
        direction: Vec3::new(0.0, 0.0, -1.0),
        ambient: 0.2,
    };
    let items = [DrawItem {
        mesh: 0,
        matrix: Transform::default().matrix(),
        color: [0.0, 1.0, 0.0, 1.0],
        texture: None,
        material: None,
    }];
    renderer
        .render(gpu, &t, &camera, &light, &items, [0.0, 0.0, 0.0, 1.0])
        .unwrap();
    assert!(gpu.take_errors().is_empty(), "GPU validation must be clean");
    let data = gpu.read_texture(&t).unwrap();
    let at = ((SIZE / 2 * SIZE + SIZE / 2) * 4) as usize;
    [data[at], data[at + 1], data[at + 2], data[at + 3]]
}

fn renderer(gpu: &Gpu) -> Renderer {
    let mut renderer = Renderer::new(gpu, TextureFormat::Rgba8Unorm).unwrap();
    renderer
        .add_mesh(gpu, &MeshData::cuboid([1.0, 1.0, 1.0]))
        .unwrap();
    renderer
}

/// The built-in shader with its fragment colour replaced by solid red.
fn red_shader() -> String {
    let source = Renderer::default_shader_source();
    let marker = "return vec4<f32>(tone_map(lit, globals.grade.y), alpha);";
    assert!(
        source.contains(marker),
        "the built-in shader changed: update this test"
    );
    source.replace(marker, "return vec4<f32>(1.0, 0.0, 0.0, 1.0);")
}

#[test]
fn a_valid_source_replaces_the_pipeline_at_once() {
    let Some(gpu) = gpu() else { return };
    let mut r = renderer(&gpu);
    let green = centre_pixel(&mut r, &gpu);
    assert!(green[1] > green[0], "the lit green cube: {green:?}");
    assert_eq!(r.shader_generation(), 0);
    r.set_shader_source(&gpu, &red_shader()).unwrap();
    assert_eq!(r.shader_generation(), 1);
    assert_eq!(centre_pixel(&mut r, &gpu), [255, 0, 0, 255]);
    assert!(r.shader_error().is_none());
}

#[test]
fn a_broken_source_is_refused_and_the_last_good_pipeline_keeps_drawing() {
    let Some(gpu) = gpu() else { return };
    let mut r = renderer(&gpu);
    r.set_shader_source(&gpu, &red_shader()).unwrap();
    let before = centre_pixel(&mut r, &gpu);
    let error = r
        .set_shader_source(&gpu, "this is not wgsl")
        .unwrap_err()
        .to_string();
    assert!(error.contains("ATL-RHI-0003"), "{error}");
    assert_eq!(
        r.shader_generation(),
        1,
        "the broken source was not applied"
    );
    assert!(r.shader_error().is_some_and(|e| e.contains("ATL-RHI-0003")));
    assert_eq!(
        centre_pixel(&mut r, &gpu),
        before,
        "still the last good shader"
    );
    // A good source clears the error.
    r.set_shader_source(&gpu, Renderer::default_shader_source())
        .unwrap();
    assert!(r.shader_error().is_none());
    assert_eq!(r.shader_generation(), 2);
    assert!(gpu.take_errors().is_empty());
}

#[test]
fn a_source_that_compiles_but_does_not_fit_the_pipeline_is_refused_too() {
    let Some(gpu) = gpu() else { return };
    let mut r = renderer(&gpu);
    let before = centre_pixel(&mut r, &gpu);
    let no_fragment = "@vertex fn vs(@location(0) p: vec3<f32>) -> @builtin(position) vec4<f32> { return vec4<f32>(p, 1.0); }";
    let error = r
        .set_shader_source(&gpu, no_fragment)
        .unwrap_err()
        .to_string();
    assert!(error.contains("ATL-RHI-"), "{error}");
    assert_eq!(r.shader_generation(), 0);
    assert_eq!(centre_pixel(&mut r, &gpu), before);
    assert!(
        gpu.take_errors().is_empty(),
        "the refused pipeline left no validation error behind"
    );
}

fn temp_file(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("atlas-hot-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("lit.wgsl")
}

#[test]
fn the_watcher_returns_the_source_once_and_again_only_when_the_content_changes() {
    let path = temp_file("watch");
    std::fs::write(&path, "one").unwrap();
    let mut watcher = ShaderWatcher::new(&path);
    assert_eq!(
        watcher.poll().unwrap().as_deref(),
        Some("one"),
        "the first poll reads the file"
    );
    assert_eq!(watcher.poll().unwrap(), None);
    std::fs::write(&path, "one").unwrap();
    assert_eq!(
        watcher.poll().unwrap(),
        None,
        "same content: not a change, whatever the timestamp"
    );
    std::fs::write(&path, "two").unwrap();
    assert_eq!(watcher.poll().unwrap().as_deref(), Some("two"));
    std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
}

#[test]
fn a_missing_file_is_a_coded_error_and_the_watcher_recovers_when_it_appears() {
    let path = temp_file("missing");
    let mut watcher = ShaderWatcher::new(&path);
    let message = watcher.poll().unwrap_err().to_string();
    assert!(message.contains("ATL-RENDER-0010"), "{message}");
    std::fs::write(&path, "x").unwrap();
    assert_eq!(watcher.poll().unwrap().as_deref(), Some("x"));
    std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
}

#[test]
fn polling_a_file_applies_edits_and_keeps_the_last_good_one_through_a_typo() {
    let Some(gpu) = gpu() else { return };
    let mut r = renderer(&gpu);
    let path = temp_file("edit");
    std::fs::write(&path, red_shader()).unwrap();
    let mut watcher = ShaderWatcher::new(&path);
    assert!(
        r.poll_shader(&gpu, &mut watcher).unwrap(),
        "the first poll applies the file"
    );
    assert_eq!(centre_pixel(&mut r, &gpu), [255, 0, 0, 255]);
    assert!(
        !r.poll_shader(&gpu, &mut watcher).unwrap(),
        "no edit, nothing to do"
    );

    std::fs::write(&path, "fn broken(").unwrap();
    let error = r.poll_shader(&gpu, &mut watcher).unwrap_err().to_string();
    assert!(error.contains("ATL-RHI-0003"), "{error}");
    assert_eq!(
        centre_pixel(&mut r, &gpu),
        [255, 0, 0, 255],
        "the typo changed nothing on screen"
    );
    assert!(
        !r.poll_shader(&gpu, &mut watcher).unwrap(),
        "the broken text is not retried until it changes again"
    );

    std::fs::write(&path, Renderer::default_shader_source()).unwrap();
    assert!(r.poll_shader(&gpu, &mut watcher).unwrap());
    let green = centre_pixel(&mut r, &gpu);
    assert!(green[1] > green[0], "back to the lit shader: {green:?}");
    std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
}
