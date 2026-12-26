//! The generic loop (`WindowLoop` over a `ViewSource` and a `Presenter`) with no ECS and no
//! simulation: it must compile and run in a build without the `ecs-extract` feature.

use std::time::Duration;

use atlas_core::Result;
use atlas_math::Vec3;
use atlas_platform::{App, Flow, FrameContext, InputState};
use atlas_render::{Camera, Light};
use atlas_runtime::{LoopOptions, Presenter, Snapshot, View, ViewSource, WindowLoop};

/// A source that always has one tick of a fixed picture.
struct FakeSource;

impl ViewSource for FakeSource {
    fn next_view(&mut self, _dt: Duration, _input: &InputState) -> Result<Option<View>> {
        let camera = Camera::looking_at(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, Vec3::Y);
        let light = Light {
            direction: Vec3::new(0.0, 0.0, -1.0),
            ambient: 0.2,
        };
        Ok(Some(View {
            ticks: 1,
            alpha: 0.5,
            snapshot: Snapshot::new(0, camera, light, [0.0; 4]),
        }))
    }

    fn quit_at(&self) -> Option<u64> {
        None
    }
}

/// A presenter that counts the pictures it is given.
#[derive(Default)]
struct CountPresenter {
    shown: u64,
}

impl Presenter for CountPresenter {
    fn present(&mut self, _view: &View, _size: (u32, u32)) -> Result<bool> {
        self.shown += 1;
        Ok(true)
    }
}

#[test]
fn the_generic_loop_compiles_without_the_feature() {
    let options = LoopOptions {
        max_frames: Some(3),
    };
    let mut frames = WindowLoop::new(FakeSource, CountPresenter::default(), options);
    let input = InputState::default();
    let ctx = FrameContext {
        frame: 0,
        delta: Duration::from_millis(16),
        size: (640, 480),
        scale_factor: 1.0,
        events: &[],
    };
    let flows: Vec<Flow> = (0..3).map(|_| frames.frame(&ctx, &input)).collect();
    assert!(matches!(flows.last(), Some(Flow::Exit)));
    let stats = frames.stats();
    assert_eq!(stats.frames, 3);
    assert_eq!(stats.presented, 3);
    assert_eq!(stats.ticks, 3);
    assert_eq!(frames.presenter().shown, 3);
}
