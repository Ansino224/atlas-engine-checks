//! What opening a sample costs the interface, printed: the longest frame and the longest pass of
//! the view until everything is drawn. It asserts nothing about time.

use std::path::Path;
use std::sync::{mpsc, Mutex};
use std::time::{Duration, Instant};

use atlas_rhi::Gpu;

use crate::session::{Session, ThemeChoice};
use crate::strings::Lang;
use crate::studio_support::{components, options, FRAME};
use crate::viewport::render::ViewportRenderer;

/// How long the frames go on: far more than either sample takes to load.
const WATCHED: Duration = Duration::from_secs(20);

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let to = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &to);
        } else {
            std::fs::copy(entry.path(), to).unwrap();
        }
    }
}

#[test]
#[ignore = "a measurement: cargo test -p atlas-studio the_frames_of_an_open -- --ignored --nocapture"]
fn the_frames_of_an_open() {
    let gpu = Gpu::shared_headless_software().unwrap();
    for sample in ["third-person", "feature-lab"] {
        let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../samples");
        let dir = std::env::temp_dir().join(format!("atlas-open-{sample}-{}", std::process::id()));
        copy_tree(&from.join(sample), &dir);
        let size = options((1600, 900), Lang::En, ThemeChoice::Dark);
        let mut s = Session::studio(crate::tests::bridge(), &size);
        let (tell, woken) = mpsc::channel();
        let tell = Mutex::new(tell);
        s.app_mut().set_wake(&crate::wake::Wake::new(move || {
            let _ = tell.lock().unwrap().send(());
        }));
        s.app_mut().set_device(Some(&gpu));
        s.app_mut().set_components(components());
        let mut renderer = ViewportRenderer::new(&gpu).unwrap();
        // What the first pass of a session costs whatever it draws: the engine's own pipelines.
        let at = Instant::now();
        s.frame(&[], FRAME);
        let first = at.elapsed();
        let at = Instant::now();
        renderer
            .draw(&gpu, &s.app().shared().view, (640, 360))
            .unwrap();
        let empty = at.elapsed();
        let start = Instant::now();
        s.app_mut().open(&dir).unwrap();
        let open = start.elapsed();
        let (mut frames, mut passes, mut last) = (Vec::new(), Vec::new(), Duration::ZERO);
        while start.elapsed() < WATCHED {
            let _ = woken.recv_timeout(FRAME);
            let at = Instant::now();
            s.frame(&[], FRAME);
            frames.push(at.elapsed());
            let at = Instant::now();
            let view = &s.app().shared().view;
            if renderer.draw(&gpu, view, (640, 360)).unwrap() {
                passes.push(at.elapsed());
                last = start.elapsed();
            }
            let uploaded = renderer.take_uploaded();
            if !uploaded.is_empty() {
                s.app_mut().release_pixels(&uploaded);
            }
        }
        frames.sort();
        let items = s.app().shared().view.draw.len();
        println!(
            "open {sample}: before it frame {first:?} and empty pass {empty:?}; open {open:?}, longest frames {:?}, passes {passes:?}, last change drawn at {last:?}, {items} items",
            &frames[frames.len().saturating_sub(3)..],
        );
        drop(s);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
