//! Pause on error in a window or view run (studio-ux-v2 PT-7): a controlled window loop prints
//! the run's diagnostic lines and ends paused after a frame whose ticks logged a coded error.

use std::sync::Arc;
use std::time::Duration;

use atlas_core::{AtlasError, Result};
use atlas_platform::{FrameDriver, InputState};

use crate::window_loop_tests::{errors_frame, Counter, Recorder};
use crate::{Control, ErrorPause, LoopOptions, Simulation as _, View, ViewSource, WindowLoop};

/// One tick per running frame; the tick `fail_at` logs a coded error through the run's pause on
/// error, as a project source does.
struct Faulty {
    ticks: u64,
    fail_at: u64,
    errors: Arc<ErrorPause>,
}

impl Faulty {
    fn tick(&mut self, ticks: u32) -> View {
        for _ in 0..ticks {
            let tick = self.ticks;
            self.ticks += 1;
            if tick == self.fail_at {
                let error = AtlasError::InvalidArgument("boom".into()).to_diagnostic();
                let line = format!("atlas run: tick {tick} {}: boom", error.code);
                self.errors.note(tick, &[], &[error]);
                let kept = self.errors.offer(vec![line]);
                assert!(kept.is_empty(), "a controlled loop takes the lines");
            }
        }
        View {
            ticks,
            alpha: 1.0,
            snapshot: Counter { ticks: self.ticks }.extract(),
        }
    }
}

impl ViewSource for Faulty {
    fn next_view(&mut self, _dt: Duration, _input: &InputState) -> Result<Option<View>> {
        Ok(Some(self.tick(1)))
    }

    fn paused_view(
        &mut self,
        _dt: Duration,
        steps: u32,
        _input: &InputState,
    ) -> Result<Option<View>> {
        Ok(Some(self.tick(steps)))
    }

    fn quit_at(&self) -> Option<u64> {
        None
    }
}

#[test]
fn window_run_pauses_on_error_and_prints_its_lines() {
    let errors = Arc::new(ErrorPause::default());
    let source = Faulty {
        ticks: 0,
        fail_at: 2,
        errors: Arc::clone(&errors),
    };
    let mut lp = WindowLoop::new(source, Recorder::default(), LoopOptions::default());
    let mut driver = FrameDriver::new((640, 480), 1.0);
    let mut lines = Vec::new();
    let mut frame = |lp: &mut WindowLoop<Faulty, Recorder>, waiting: &[Control]| {
        let mut queue: std::collections::VecDeque<Control> = waiting.iter().copied().collect();
        let mut poll = || queue.pop_front();
        errors_frame(&mut driver, lp, &mut poll, &mut lines, Some(&errors));
    };
    frame(&mut lp, &[Control::PauseOnError(true)]);
    frame(&mut lp, &[]);
    frame(&mut lp, &[]);
    assert!(lp.paused(), "paused at the end of the error's frame");
    for _ in 0..3 {
        frame(&mut lp, &[]);
    }
    assert_eq!(lp.source().ticks, 3, "no tick while paused");
    frame(&mut lp, &[Control::Resume]);
    assert_eq!(lp.source().ticks, 4);
    let code = AtlasError::InvalidArgument(String::new())
        .to_diagnostic()
        .code
        .to_string();
    assert_eq!(
        lines,
        [
            format!("atlas run: tick 2 {code}: boom"),
            format!("atlas run: paused on error {code} after tick 2"),
            "atlas run: resumed at tick 3".to_owned(),
        ]
    );
    // Without the line, an error never pauses the window.
    let errors = Arc::new(ErrorPause::default());
    let source = Faulty {
        ticks: 0,
        fail_at: 0,
        errors: Arc::clone(&errors),
    };
    let mut lp = WindowLoop::new(source, Recorder::default(), LoopOptions::default());
    let mut lines = Vec::new();
    for _ in 0..3 {
        errors_frame(
            &mut driver,
            &mut lp,
            &mut || None,
            &mut lines,
            Some(&errors),
        );
    }
    assert!(!lp.paused());
    assert_eq!(lp.source().ticks, 3);
    assert_eq!(lines.len(), 1, "the error line is still printed: {lines:?}");
}
