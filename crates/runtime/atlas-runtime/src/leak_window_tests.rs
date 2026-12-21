//! A game window that stays open keeps nothing per frame, size, lost surface or lost device,
//! graphics objects included (they are memory of this process too).

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use atlas_memtrack_alloc::flat;
use atlas_rhi::SurfaceFault;

use crate::window_loss_tests::Game;

/// Repeats `cycle` over a game window, on a machine that has the software adapter.
fn window(name: &str, cycles: u32, mut cycle: impl FnMut(&mut Game)) {
    if Game::new().is_none() {
        return;
    }
    let measured = flat(cycles, || Game::new().unwrap(), |game| cycle(game)).unwrap();
    println!("{name}: {measured}");
}

#[test]
fn the_frames_of_a_window_leave_nothing() {
    window("frames", 150, |game| {
        game.frames(2);
    });
}

#[test]
fn a_window_that_changes_size_leaves_nothing() {
    let mut n = 0;
    window("resize", 60, |game| {
        n += 1;
        game.resize(64 + n % 50, 36 + n % 30);
        game.frames(2);
    });
}

#[test]
fn a_lost_surface_leaves_nothing() {
    window("lost surface", 60, |game| {
        game.window.fault(SurfaceFault::Lost);
        game.frames(3);
    });
}

#[test]
fn a_lost_device_leaves_nothing() {
    let mut losses = 0;
    window("lost device", 6, |game| {
        for _ in 0..atlas_rhi::SURFACE_LOSSES_IN_A_ROW {
            game.window.fault(SurfaceFault::Lost);
        }
        game.frames(6);
        losses += 1;
        assert_eq!(game.made_again(), losses);
    });
}
