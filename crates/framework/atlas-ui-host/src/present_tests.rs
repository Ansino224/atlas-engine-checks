//! The pure parts of the presenter: rectangle clamping, the upload plan, the minimised case.

use atlas_ui::layout::PhysRect;

use crate::present::{clamp_rect, draw_order, drawable, plan_upload, Draw, Upload};

fn r(x: i32, y: i32, w: i32, h: i32) -> PhysRect {
    PhysRect { x, y, w, h }
}

#[test]
fn view_layer_drawn_below_ui_image() {
    // The layers (a 3D view) go first; the image goes last, over them, so a menu of the image
    // is never covered and its transparent hole shows the layer under it.
    assert_eq!(draw_order(0), [Draw::Image]);
    assert_eq!(draw_order(2), [Draw::Layer(0), Draw::Layer(1), Draw::Image]);
}

#[test]
fn a_rectangle_is_clamped_to_the_surface_and_an_empty_one_is_dropped() {
    assert_eq!(
        clamp_rect(r(10, 10, 20, 20), 100, 100),
        Some(r(10, 10, 20, 20))
    );
    assert_eq!(
        clamp_rect(r(-5, -5, 20, 20), 100, 100),
        Some(r(0, 0, 15, 15))
    );
    assert_eq!(
        clamp_rect(r(90, 90, 50, 50), 100, 100),
        Some(r(90, 90, 10, 10))
    );
    assert_eq!(clamp_rect(r(100, 0, 5, 5), 100, 100), None);
    assert_eq!(clamp_rect(r(0, 0, 0, 5), 100, 100), None);
    assert_eq!(clamp_rect(r(0, 0, -3, 5), 100, 100), None);
    assert_eq!(clamp_rect(r(i32::MAX, 0, 5, 5), 100, 100), None);
    assert_eq!(
        clamp_rect(r(-5, 0, i32::MAX, 5), 100, 100),
        Some(r(0, 0, 100, 5))
    );
}

#[test]
fn a_zero_size_is_not_drawable() {
    assert!(drawable((1, 1)));
    assert!(!drawable((0, 10)));
    assert!(!drawable((10, 0)));
}

#[test]
fn no_damage_uploads_nothing_and_a_forced_frame_uploads_everything() {
    assert_eq!(plan_upload(&[], 100, 100, false), Upload::Nothing);
    assert_eq!(plan_upload(&[], 100, 100, true), Upload::Whole);
    assert_eq!(
        plan_upload(&[r(500, 500, 5, 5)], 100, 100, false),
        Upload::Nothing
    );
}

#[test]
fn a_small_damage_uploads_its_regions_and_a_large_one_the_whole_image() {
    let small = [r(10, 10, 20, 20), r(50, 50, 10, 10)];
    assert_eq!(
        plan_upload(&small, 100, 100, false),
        Upload::Regions(small.to_vec())
    );
    assert_eq!(
        plan_upload(&[r(0, 0, 100, 60)], 100, 100, false),
        Upload::Whole
    );
    // Half the area is the limit: below it the region is sent as it is.
    assert_eq!(
        plan_upload(&[r(0, 0, 100, 49)], 100, 100, false),
        Upload::Regions(vec![r(0, 0, 100, 49)])
    );
}

#[test]
fn regions_are_clamped_in_the_plan() {
    assert_eq!(
        plan_upload(&[r(-10, -10, 30, 30)], 100, 100, false),
        Upload::Regions(vec![r(0, 0, 20, 20)])
    );
}

#[test]
fn a_layer_rectangle_becomes_clip_space_with_y_up() {
    use crate::present::layer_clip;
    assert_eq!(
        layer_clip(r(0, 0, 100, 50), 100, 50),
        Some([-1.0, 1.0, 1.0, -1.0])
    );
    assert_eq!(
        layer_clip(r(25, 10, 50, 20), 100, 40),
        Some([-0.5, 0.5, 0.5, -0.5])
    );
    // Partly outside: kept whole (the GPU clips), so the picture is not stretched.
    assert_eq!(
        layer_clip(r(-50, 0, 100, 40), 100, 40),
        Some([-2.0, 1.0, 0.0, -1.0])
    );
    assert_eq!(layer_clip(r(0, 0, 0, 10), 100, 40), None);
    assert_eq!(layer_clip(r(0, 0, 10, 10), 0, 40), None);
    assert_eq!(
        layer_clip(r(200, 0, 10, 10), 100, 40),
        None,
        "fully outside"
    );
}
