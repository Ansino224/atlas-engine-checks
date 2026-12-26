//! The viewport's renderer warmed on a thread of its own while the start screen shows
//! (L-studio-123): its first pass is drawn there, counts as no pass and leaves no picture.
//! GPU tests skip with a message when there is no adapter.

use std::thread;

use atlas_rhi::Gpu;

use super::render::{ViewportRenderer, WARM_SIDE};
use super::state::ViewState;
use super::warm::Warming;

fn gpu() -> Option<Gpu> {
    match Gpu::shared_headless() {
        Ok(gpu) => Some(gpu),
        Err(e) => {
            eprintln!("skipping GPU test: {e}");
            None
        }
    }
}

#[test]
fn the_first_pass_of_the_viewport_is_drawn_on_a_thread_of_its_own() {
    let Some(gpu) = gpu() else { return };
    let renderer = ViewportRenderer::new(&gpu).unwrap();
    let mut warming = Warming::start(&gpu, renderer).unwrap();
    let renderer = warming.get(&gpu).unwrap();
    let on = renderer.warmed_on().expect("a warm pass was drawn");
    assert_ne!(on, thread::current().id(), "not on the interface thread");
    assert_eq!(renderer.passes(), 0, "the warm pass is not one of the view");
    assert!(renderer.texture().is_none(), "it leaves no picture");
    assert!(renderer.take_problems().is_empty());
    // The view's own first pass at the same size draws.
    let side = (WARM_SIDE, WARM_SIDE);
    assert!(renderer.draw(&gpu, &ViewState::default(), side).unwrap());
    assert_eq!(renderer.passes(), 1);
}

#[test]
fn a_renderer_is_not_shown_before_its_warm_pass_ends() {
    let Some(gpu) = gpu() else { return };
    let renderer = ViewportRenderer::new(&gpu).unwrap();
    let mut warming = Warming::start(&gpu, renderer).unwrap();
    // Whatever the thread did so far, nothing is drawn on the screen from it.
    assert!(warming.texture().is_none());
    warming.get(&gpu).unwrap();
    assert!(warming.texture().is_none());
    assert!(warming.ready_mut().is_some(), "ready once waited for");
}
