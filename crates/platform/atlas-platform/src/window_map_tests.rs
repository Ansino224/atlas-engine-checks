//! The window events as data: how keys, pointer shapes, buttons and wheel deltas of the
//! windowing library map to the platform's own. No window is created.

use super::*;

#[test]
fn letters_digits_and_named_keys_map_to_atlas_keys() {
    assert_eq!(map_key_code(KeyCode::KeyA), Key::Char('A'));
    assert_eq!(map_key_code(KeyCode::Digit7), Key::Char('7'));
    assert_eq!(map_key_code(KeyCode::Space), Key::Space);
    assert_eq!(map_key_code(KeyCode::ArrowLeft), Key::Left);
    assert_eq!(map_key_code(KeyCode::F5), Key::F(5));
    assert_eq!(
        map_key_code(KeyCode::ShiftLeft),
        map_key_code(KeyCode::ShiftRight)
    );
    assert_eq!(
        map_key_code(KeyCode::Enter),
        map_key_code(KeyCode::NumpadEnter)
    );
}

#[test]
fn unknown_keys_get_stable_distinct_codes() {
    let a = map_key_code(KeyCode::AudioVolumeUp);
    let b = map_key_code(KeyCode::AudioVolumeDown);
    assert!(matches!(a, Key::Other(_)) && matches!(b, Key::Other(_)));
    assert_ne!(a, b);
    assert_eq!(a, map_key_code(KeyCode::AudioVolumeUp));
    // A key without its own variant is found again by its name.
    assert_eq!(a, Key::named("AudioVolumeUp"));
    assert_eq!(map_key_code(KeyCode::Period), Key::named("Period"));
    assert_eq!(map_key_code(KeyCode::Numpad7), Key::named("Numpad7"));
}

#[test]
fn pointer_shapes_map_one_to_one() {
    let all = [
        (CursorShape::Default, CursorIcon::Default),
        (CursorShape::Pointer, CursorIcon::Pointer),
        (CursorShape::Text, CursorIcon::Text),
        (CursorShape::Move, CursorIcon::Move),
        (CursorShape::ResizeColumn, CursorIcon::ColResize),
        (CursorShape::ResizeRow, CursorIcon::RowResize),
        (CursorShape::NotAllowed, CursorIcon::NotAllowed),
    ];
    for (shape, icon) in all {
        assert_eq!(cursor_icon(shape), icon);
    }
}

#[test]
fn mouse_buttons_map_one_to_one() {
    use winit::event::MouseButton as M;
    assert_eq!(map_mouse_button(M::Left), MouseButton::Left);
    assert_eq!(map_mouse_button(M::Forward), MouseButton::Forward);
    assert_eq!(map_mouse_button(M::Other(9)), MouseButton::Other(9));
}

#[test]
fn line_deltas_pass_through_and_pixel_deltas_become_lines() {
    assert_eq!(
        scroll_lines(&MouseScrollDelta::LineDelta(1.0, -2.0)),
        (1.0, -2.0)
    );
    let pixels = MouseScrollDelta::PixelDelta(winit::dpi::PhysicalPosition::new(80.0, -40.0));
    assert_eq!(scroll_lines(&pixels), (2.0, -1.0));
}

#[test]
fn window_level_events_translate() {
    assert_eq!(
        translate(&WindowEvent::CloseRequested),
        vec![PlatformEvent::CloseRequested]
    );
    assert_eq!(
        translate(&WindowEvent::Focused(false)),
        vec![PlatformEvent::FocusLost]
    );
    assert_eq!(
        translate(&WindowEvent::Resized(winit::dpi::PhysicalSize::new(
            640, 480
        ))),
        vec![PlatformEvent::Resized {
            width: 640,
            height: 480
        }]
    );
    assert!(translate(&WindowEvent::Destroyed).is_empty());
}

#[test]
fn this_backend_reports_window_capabilities() {
    let caps = capabilities();
    assert!(caps.contains(Capabilities::WINDOWS | Capabilities::RAW_MOUSE));
    assert!(!caps.contains(Capabilities::TOUCH));
}
