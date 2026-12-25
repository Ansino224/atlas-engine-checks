//! The colour behind a game's picture is the one the picture has where nothing is drawn.

use atlas_camera::Picture;

use crate::project::run_project;
use crate::window_behind::BEHIND;
use crate::window_recovery_tests::Folder;

#[test]
fn behind_a_game_is_the_colour_of_its_bars_and_of_its_empty_picture() {
    let folder = Folder::new();
    let run = run_project(folder.path(), |_| {}).unwrap();
    // Black is the same in linear light and encoded.
    let clear = run.extract().clear.map(|c| (c * 255.0) as u8);
    assert_eq!(clear[..3], BEHIND, "what a run clears to");
    // One pixel in the middle of three: the first is a bar.
    let picture = Picture {
        x: 1,
        y: 0,
        width: 1,
        height: 1,
    };
    let framed = crate::bars::padded(vec![9; 4], picture, (3, 1));
    assert_eq!(framed[..3], BEHIND, "the bars");
}
