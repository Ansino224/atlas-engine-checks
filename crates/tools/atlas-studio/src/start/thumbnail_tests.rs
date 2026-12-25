//! The project's picture (`hub.md` section 11.2, HS-15c): a clean render written by a worker as
//! two JPEG files (1920 by 1080 and its 192 by 108 row copy), made on save, on close and once
//! after an open without one; the start screen decodes them on a worker, keeps only the
//! selection's large picture and draws them cover-fitted.

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use atlas_ui::paint::{Filter, Fit};

use super::{
    read, write, Loader, Picture, Size, Writer, LOADER_THREAD, OLD_FILE, PART, PICTURE_FILE,
    PICTURE_SIZE, ROW_FILE, ROW_SIZE,
};
use crate::start::recent::RecentProjects;
use crate::start::view;
use crate::start_tests::{project_in, row, start, Rig2, State, NOW};
use crate::strings::Lang;

/// How long a test waits for a worker before it fails: a guard against a hang only, never a
/// speed claim (three agents' builds stretched short guards past, 2026-12-06).
const DEADLINE: Duration = Duration::from_mins(5);

/// A folder of its own for one test, deleted on drop.
struct Dir(PathBuf);

impl Dir {
    fn new(test: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "atlas-studio-picture-{test}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A picture with a horizontal ramp in red and a vertical one in green.
fn ramp(width: u32, height: u32) -> Picture {
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let r = u8::try_from(x * 255 / width.max(1)).unwrap();
            let g = u8::try_from(y * 255 / height.max(1)).unwrap();
            rgba.extend_from_slice(&[r, g, 96, 255]);
        }
    }
    Picture {
        width,
        height,
        rgba,
    }
}

fn jpeg_size(path: &Path) -> (u32, u32) {
    let image = atlas_image::Image::from_jpeg(&std::fs::read(path).unwrap(), 8192).unwrap();
    (image.width(), image.height())
}

#[test]
fn picture_is_written_at_1920_by_1080() {
    let dir = Dir::new("large");
    write(&dir.0, &ramp(PICTURE_SIZE.0, PICTURE_SIZE.1)).unwrap();
    assert_eq!(jpeg_size(&dir.0.join(PICTURE_FILE)), (1920, 1080));
    // Another shape is cover-fitted to the same size, never stretched.
    write(&dir.0, &ramp(1000, 1000)).unwrap();
    assert_eq!(jpeg_size(&dir.0.join(PICTURE_FILE)), (1920, 1080));
    assert!(!dir.0.join(format!("{PICTURE_FILE}{PART}")).exists());
    let large = read(&dir.0, Size::Large).unwrap();
    assert_eq!((large.width, large.height), PICTURE_SIZE);
}

#[test]
fn row_copy_is_written_at_192_by_108() {
    let dir = Dir::new("row");
    write(&dir.0, &Picture::solid(1920, 1080, [200, 40, 60, 255])).unwrap();
    assert_eq!(jpeg_size(&dir.0.join(ROW_FILE)), (192, 108));
    let small = read(&dir.0, Size::Row).unwrap();
    assert_eq!((small.width, small.height), ROW_SIZE);
    // Area-filtered from the large one: the colour survives within the JPEG's error.
    let at = small.rgba.chunks_exact(4).nth(108 / 2 * 192 + 96).unwrap();
    for (got, want) in at.iter().zip([200_u8, 40, 60]) {
        assert!(got.abs_diff(want) <= 6, "{at:?}");
    }
}

/// A view with a unit cube, selected, the grid on, seen from above the ground.
fn cube_view() -> crate::viewport::state::ViewState {
    use crate::viewport::meshes::ModelPart;
    let mut view = crate::viewport::state::ViewState::default();
    view.meshes.add_model(
        "cube",
        vec![ModelPart {
            mesh: atlas_render::MeshData::cuboid([1.0; 3]),
            matrix: atlas_math::Mat4::IDENTITY,
            color: [0.8, 0.8, 0.8, 1.0],
            texture: None,
            material: None,
        }],
    );
    let placed = crate::viewport::model::items(
        &view.meshes,
        "ent_cube",
        "cube",
        atlas_math::Mat4::from_translation(atlas_math::Vec3::new(0.0, 2.0, 0.0)),
    );
    view.draw.set_entity("ent_cube", placed);
    view.camera_op(|c| {
        c.target = atlas_math::Vec3::new(0.0, 1.0, 0.0);
        c.distance = 8.0;
        c.pitch = 0.6;
        c.yaw = 0.6;
        c.grid = true;
    });
    view
}

#[test]
fn picture_has_no_gizmos_or_grid() {
    use crate::viewport::render::ViewportRenderer;
    let gpu = match atlas_rhi::Gpu::shared_headless() {
        Ok(gpu) => gpu,
        Err(e) => {
            eprintln!("skipping GPU test: {e}");
            return;
        }
    };
    let view = cube_view();
    let size = (192, 108);
    // The editor's own pass draws the grid and the axes.
    let mut editor = ViewportRenderer::new(&gpu).unwrap();
    assert!(editor.draw(&gpu, &view, size).unwrap());
    let with_grid = editor.read(&gpu).unwrap();
    // The picture comes from the same renderer, with the same uploads, and shows the solid
    // pass alone: what a renderer drawing no grid, outline, axes or gizmo draws.
    let picture = editor.draw_picture(&gpu, &view, size).unwrap();
    assert_eq!((picture.width(), picture.height()), size);
    let clean = gpu.read_texture(&picture).unwrap();
    let mut solid = ViewportRenderer::new(&gpu).unwrap().solid_only();
    assert!(solid.draw(&gpu, &view, size).unwrap());
    assert_eq!(
        clean,
        solid.read(&gpu).unwrap(),
        "no grid, gizmo or outline"
    );
    assert_ne!(clean, with_grid, "the editor's pass has them");
    // The viewport's own picture is left as it was.
    assert_eq!(editor.read(&gpu).unwrap(), with_grid);
    assert!(gpu.take_errors().is_empty());
}

/// A held writer, the gate that lets one write go, the signal of a write that began, and the
/// folders written in order.
type Held = (
    Writer,
    mpsc::Sender<()>,
    mpsc::Receiver<()>,
    Arc<Mutex<Vec<PathBuf>>>,
);

/// A writer whose writes wait for a gate; it records the folders it wrote, in order.
fn held_writer() -> Held {
    let (gate, held) = mpsc::channel::<()>();
    let (began, started) = mpsc::channel::<()>();
    let held = Mutex::new(held);
    let wrote = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&wrote);
    let writer = Writer::start(
        Box::new(move |root: &Path, _: &Picture| {
            let _ = began.send(());
            let _ = held.lock().unwrap().recv_timeout(DEADLINE);
            log.lock().unwrap().push(root.to_path_buf());
            Ok(())
        }),
        crate::wake::Wake::default(),
    );
    (writer, gate, started, wrote)
}

/// The writes `writer` reports, waiting until `n` came.
fn finished(writer: &mut Writer, n: usize) -> Vec<PathBuf> {
    let until = Instant::now() + DEADLINE;
    let mut done = Vec::new();
    while done.len() < n && Instant::now() < until {
        done.extend(writer.take_done().into_iter().map(|(root, r)| {
            r.unwrap();
            root
        }));
        std::thread::yield_now();
    }
    done
}

#[test]
fn save_does_not_wait_for_the_picture() {
    // The writer: a request returns while the write is still held.
    let (mut writer, gate, started, wrote) = held_writer();
    writer.request(PathBuf::from("a"), Picture::solid(4, 4, [1; 4]));
    started.recv_timeout(DEADLINE).unwrap();
    assert!(writer.take_done().is_empty(), "the write is held");
    gate.send(()).unwrap();
    assert_eq!(finished(&mut writer, 1), [PathBuf::from("a")]);
    assert_eq!(*wrote.lock().unwrap(), [PathBuf::from("a")]);
    // The Studio: a save asks for a picture and writes none itself.
    let state = State::new("picture_save");
    let dir = project_in(&state.0, "saved");
    let mut r = start(&state, Lang::En);
    r.s.app_mut().open(&dir).unwrap();
    r.settle();
    let _ = r.s.app_mut().take_picture(true);
    r.s.app_mut().save();
    assert!(
        !dir.join(PICTURE_FILE).exists(),
        "nothing written by the save"
    );
    assert_eq!(r.s.app_mut().take_picture(false), Some(dir.clone()));
    assert_eq!(r.s.app_mut().take_picture(true), None, "asked once");
}

#[test]
fn newer_request_replaces_the_picture_in_flight() {
    let (mut writer, gate, started, wrote) = held_writer();
    writer.request(PathBuf::from("first"), Picture::solid(4, 4, [1; 4]));
    started.recv_timeout(DEADLINE).unwrap();
    // While the first is written, three more come: only the newest is written next.
    for name in ["second", "third", "newest"] {
        writer.request(PathBuf::from(name), Picture::solid(4, 4, [2; 4]));
    }
    for _ in 0..4 {
        let _ = gate.send(());
    }
    let done = finished(&mut writer, 2);
    assert_eq!(done, [PathBuf::from("first"), PathBuf::from("newest")]);
    assert_eq!(*wrote.lock().unwrap(), done);
}

#[test]
fn failed_write_keeps_the_old_picture() {
    let dir = Dir::new("failed");
    write(&dir.0, &Picture::solid(1920, 1080, [200, 40, 60, 255])).unwrap();
    let (large, small) = (
        std::fs::read(dir.0.join(PICTURE_FILE)).unwrap(),
        std::fs::read(dir.0.join(ROW_FILE)).unwrap(),
    );
    // The row copy's temporary name is taken by a folder: that write fails.
    std::fs::create_dir_all(dir.0.join(format!("{ROW_FILE}{PART}"))).unwrap();
    let failed = write(&dir.0, &Picture::solid(1920, 1080, [20, 40, 200, 255]));
    assert!(failed.is_err());
    assert_eq!(std::fs::read(dir.0.join(PICTURE_FILE)).unwrap(), large);
    assert_eq!(std::fs::read(dir.0.join(ROW_FILE)).unwrap(), small);
    assert!(!dir.0.join(format!("{PICTURE_FILE}{PART}")).exists());
}

#[test]
fn picture_is_made_once_after_open_when_absent() {
    let state = State::new("picture_open");
    let dir = project_in(&state.0, "fresh");
    let mut r = start(&state, Lang::En);
    r.s.app_mut().open(&dir).unwrap();
    // Not before the viewport has drawn a frame, then once.
    assert_eq!(r.s.app_mut().take_picture(false), None);
    assert_eq!(r.s.app_mut().take_picture(true), Some(dir.clone()));
    assert_eq!(r.s.app_mut().take_picture(true), None);
    // Close Project makes one too.
    r.s.app_mut().close_project();
    assert_eq!(r.s.app_mut().take_picture(false), Some(dir.clone()));
    // A project that has its picture gets none after an open.
    write(&dir, &Picture::solid(8, 8, [9; 4])).unwrap();
    r.s.app_mut().open(&dir).unwrap();
    assert_eq!(r.s.app_mut().take_picture(true), None);
}

#[test]
fn old_thumbnail_loads() {
    let dir = Dir::new("old");
    std::fs::create_dir_all(dir.0.join(".atlas")).unwrap();
    let png = atlas_ui::paint::png::encode_rgba(128, 72, &vec![90_u8; 128 * 72 * 4]);
    std::fs::write(dir.0.join(OLD_FILE), png).unwrap();
    let old = read(&dir.0, Size::Row).unwrap();
    assert_eq!((old.width, old.height), (128, 72));
    assert!(read(&dir.0, Size::Large).is_none(), "no large picture yet");
    // A new row copy wins over the old file.
    write(&dir.0, &Picture::solid(1920, 1080, [9; 4])).unwrap();
    assert_eq!(read(&dir.0, Size::Row).unwrap().width, ROW_SIZE.0);
}

#[test]
fn oversized_thumbnail_is_refused() {
    let dir = Dir::new("oversized");
    std::fs::create_dir_all(dir.0.join(".atlas")).unwrap();
    let jpeg = |w: u32, h: u32| {
        let image = atlas_image::Image::new(w, h, vec![80; (w * h * 4) as usize]).unwrap();
        image.to_jpeg(80).unwrap()
    };
    // A row copy far larger than a row, a picture wider than twice the stored size.
    std::fs::write(dir.0.join(ROW_FILE), jpeg(1000, 1000)).unwrap();
    std::fs::write(dir.0.join(PICTURE_FILE), jpeg(4000, 64)).unwrap();
    assert!(read(&dir.0, Size::Row).is_none());
    assert!(read(&dir.0, Size::Large).is_none());
    let png = atlas_ui::paint::png::encode_rgba(1024, 8, &vec![90_u8; 1024 * 8 * 4]);
    std::fs::remove_file(dir.0.join(ROW_FILE)).unwrap();
    std::fs::write(dir.0.join(OLD_FILE), png).unwrap();
    assert!(
        read(&dir.0, Size::Row).is_none(),
        "an old file over the limit"
    );
    // A file that does not read is no picture either.
    std::fs::write(dir.0.join(ROW_FILE), b"not a picture").unwrap();
    assert!(read(&dir.0, Size::Row).is_none());
}

/// A test's pictures: the row copy or the large picture in a flat colour of its name.
#[expect(clippy::unnecessary_wraps, reason = "the signature of a probe")]
fn flat(dir: &Path, size: Size) -> Option<Picture> {
    let shade = u8::try_from(dir.to_string_lossy().len() * 9 % 80).unwrap();
    let (w, h) = match size {
        Size::Row => ROW_SIZE,
        Size::Large => PICTURE_SIZE,
    };
    Some(Picture::solid(w, h, [60 + shade, 90, 120, 255]))
}

/// The start screen over projects `names` (folder `C:/p/<name>`), each with pictures, the newest
/// first; `select` rows down from the first.
fn listed(test: &str, names: &[&str]) -> (State, Rig2) {
    let state = State::new(test);
    let mut list = RecentProjects::default();
    for (i, name) in names.iter().enumerate() {
        let at = NOW - 1000 - u64::try_from(i).unwrap();
        list.touch(&format!("C:/p/{name}"), name, at);
    }
    list.save(&state.file()).unwrap();
    let mut r = start(&state, Lang::En);
    r.s.app_mut().set_recent_probe(|_| true, flat);
    r.s.app_mut().set_recent_file(state.file());
    r.s.sync_images();
    r.settle();
    (state, r)
}

fn select_row(r: &mut Rig2, name: &str) {
    r.click(&[view::LIST, &row(name)]);
    r.s.sync_images();
    r.settle();
}

#[test]
fn only_the_selected_picture_is_kept_large() {
    let names = ["alpha", "bravo", "charlie", "delta", "echo"];
    let (_state, mut r) = listed("kept_large", &names);
    let path = |n: &str| format!("C:/p/{n}");
    assert_eq!(r.selected(), Some(path("alpha")));
    // The selection and the row below (the first row has none above).
    assert_eq!(r.studio().large_pictures(), [path("alpha"), path("bravo")]);
    select_row(&mut r, "charlie");
    assert_eq!(
        r.studio().large_pictures(),
        [path("bravo"), path("charlie"), path("delta")]
    );
    select_row(&mut r, "echo");
    assert_eq!(r.studio().large_pictures(), [path("delta"), path("echo")]);
    // A project open keeps none.
    let state = State::new("kept_large_open");
    let dir = project_in(&state.0, "opened");
    r.s.app_mut().open(&dir).unwrap();
    r.s.sync_images();
    assert!(r.studio().large_pictures().is_empty());
}

#[test]
fn rows_decode_off_the_ui_thread() {
    // The probe paints its picture red on the loader's thread and blue anywhere else.
    #[expect(clippy::unnecessary_wraps, reason = "the signature of a probe")]
    fn painted(_: &Path, _: Size) -> Option<Picture> {
        let worker = std::thread::current().name() == Some(LOADER_THREAD);
        let colour = if worker {
            [255, 0, 0, 255]
        } else {
            [0, 0, 255, 255]
        };
        Some(Picture::solid(2, 2, colour))
    }
    let mut loader = Loader::threaded(painted, None);
    for name in ["one", "two", "three"] {
        loader.request(name, Size::Row);
    }
    let until = Instant::now() + DEADLINE;
    let mut got = Vec::new();
    while got.len() < 3 && Instant::now() < until {
        got.extend(loader.take());
        std::thread::yield_now();
    }
    let paths: Vec<&str> = got.iter().map(|l| l.path.as_str()).collect();
    assert_eq!(paths, ["one", "two", "three"], "in the order asked");
    for loaded in &got {
        let picture = loaded.picture.as_ref().unwrap();
        assert_eq!(
            &picture.rgba[..4],
            [255, 0, 0, 255],
            "decoded on the worker"
        );
    }
}

#[test]
fn row_picture_is_centred_and_fills_its_cell() {
    let (_state, r) = listed("row_centred", &["alpha", "bravo"]);
    let tree = r.s.host().tree();
    let rect = |path: &[&str]| tree.layout_abs_rect(r.node(path).unwrap()).unwrap();
    for name in ["alpha", "bravo"] {
        let line = rect(&[view::LIST, &row(name)]);
        let pic = rect(&[view::LIST, &row(name), view::PICTURE]);
        assert!((pic.w - 96.0).abs() < 0.01, "{pic:?}");
        assert!((pic.h - 54.0).abs() < 0.01, "{pic:?}");
        let (above, below) = (pic.y - line.y, line.y + line.h - (pic.y + pic.h));
        assert!((above - 5.0).abs() < 0.01, "{above} above in {line:?}");
        assert!((below - 5.0).abs() < 0.01, "{below} below in {line:?}");
    }
}

#[test]
fn panel_picture_is_cover_fitted() {
    // A square picture in the 16:9 panel: cover fills the whole panel, cropping top and bottom.
    #[expect(clippy::unnecessary_wraps, reason = "the signature of a probe")]
    fn square(_: &Path, which: Size) -> Option<Picture> {
        let edge = match which {
            Size::Row => 108,
            Size::Large => 1080,
        };
        Some(Picture::solid(edge, edge, [230, 120, 20, 255]))
    }
    let (_state, mut r) = listed("panel_cover", &["alpha"]);
    r.s.app_mut().set_recent_probe(|_| true, square);
    r.s.sync_images();
    // One frame: the node that shows a new picture is painted again in the frame it arrives.
    r.s.frame(&[], crate::studio_support::FRAME);
    let node = r.node(&[view::DETAIL, view::PICTURE]).unwrap();
    let (image, size) = r.studio().start_picture(node).unwrap();
    assert_eq!((image.fit, image.filter), (Fit::Cover, Filter::Bilinear));
    assert_eq!(size, (1080, 1080), "the large picture, not the row copy");
    let pic = r.s.host().tree().layout_abs_rect(node).unwrap();
    let surface = r.s.host().surface();
    #[expect(clippy::cast_possible_truncation, reason = "pixel positions")]
    #[expect(clippy::cast_sign_loss, reason = "pixel positions")]
    let at = |x: f32, y: f32| surface.pixel(x as u32, y as u32);
    for (x, y) in [
        (pic.x + 2.0, pic.y + 2.0),
        (pic.x + pic.w - 3.0, pic.y + pic.h - 3.0),
        (pic.x + pic.w / 2.0, pic.y + 2.0),
    ] {
        assert_eq!(at(x, y)[..3], [230, 120, 20], "covered at {x} {y}");
    }
}

/// The two workers, started and stopped as a Studio opens and closes projects: no thread, no
/// picture and no answer stays.
#[test]
fn workers_that_start_and_stop_leave_nothing() {
    let probe: super::Probe = |_, _| Some(Picture::solid(16, 9, [1, 2, 3, 255]));
    let measured = atlas_memtrack_alloc::flat(
        40,
        || (),
        |()| {
            let mut writer = Writer::start(|_, _| Ok(()), crate::wake::Wake::default());
            let mut loader = Loader::threaded(probe, None);
            for n in 0..4 {
                writer.request(PathBuf::from("a"), Picture::solid(16, 9, [n, 0, 0, 255]));
                loader.request("a", Size::Row);
            }
            let from = Instant::now();
            let mut read = 0;
            while read < 4 {
                read += loader.take().len();
                assert!(from.elapsed() < DEADLINE, "{read} of 4 read");
                std::thread::yield_now();
            }
        },
    )
    .unwrap();
    println!("picture workers: {measured}");
}
