//! The window configuration as data: how it maps to the attributes the windowing library gets.
//! No window is created.

use winit::dpi::{LogicalSize, PhysicalPosition, Position};

use super::{attributes, WindowConfig};

#[test]
fn window_config_defaults_are_visible_and_active() {
    let config = WindowConfig::default();
    assert!(config.visible);
    assert!(config.active);
    assert_eq!(config.position, None);
    let attrs = attributes(&config);
    assert!(attrs.visible);
    assert!(attrs.active);
    assert!(attrs.position.is_none());
}

#[test]
fn window_config_hidden_sets_the_attributes() {
    let config = WindowConfig::default().hidden();
    assert!(!config.visible && !config.active);
    let attrs = attributes(&config);
    assert!(!attrs.visible, "a hidden window is created invisible");
    assert!(!attrs.active, "a hidden window never takes the focus");
    assert_eq!(attrs.inner_size, Some(LogicalSize::new(1280, 720).into()));
    assert!(attrs.resizable);
}

#[test]
fn window_config_position_and_inactive_map_one_to_one() {
    let config = WindowConfig {
        active: false,
        position: Some((-32000, 10)),
        ..WindowConfig::default()
    };
    let attrs = attributes(&config);
    assert!(attrs.visible && !attrs.active);
    assert_eq!(
        attrs.position,
        Some(Position::Physical(PhysicalPosition::new(-32000, 10)))
    );
}
