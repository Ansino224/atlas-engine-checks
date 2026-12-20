//! The window configuration as data: how it maps to the attributes the windowing library gets.
//! No window is created.

use winit::dpi::{LogicalSize, PhysicalPosition, Position};

use super::{attributes, IconPicture, WindowConfig, WindowIcon, HEADLESS_WINDOWS_VAR, OFF_SCREEN};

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

/// The owner's rule (2026-12-05): a window an automated run opens is off every screen and out of
/// the taskbar, not only invisible.
#[test]
fn window_config_hidden_is_off_screen_and_out_of_the_taskbar() {
    let config = WindowConfig::default().hidden();
    assert_eq!(config.position, Some(OFF_SCREEN));
    assert!(!config.taskbar);
    let attrs = attributes(&config);
    assert_eq!(
        attrs.position,
        Some(Position::Physical(PhysicalPosition::new(-32000, -32000)))
    );
    #[cfg(windows)]
    assert!(
        format!("{attrs:?}").contains("skip_taskbar: true"),
        "the window is kept out of the taskbar"
    );
}

#[test]
fn a_shown_window_is_in_the_taskbar() {
    let config = WindowConfig::default();
    assert!(config.taskbar);
    #[cfg(windows)]
    assert!(format!("{:?}", attributes(&config)).contains("skip_taskbar: false"));
}

/// The test tooling sets `ATLAS_HEADLESS_WINDOWS=1` (atlas-ci, res.py); every window of such a
/// run is the hidden one, whatever its caller asked for. Any other value changes nothing.
#[test]
fn the_automated_run_variable_forces_the_hidden_window() {
    use std::ffi::OsStr;
    let shown = WindowConfig {
        position: Some((10, 10)),
        ..WindowConfig::default()
    };
    let forced = shown.clone().automated(Some(OsStr::new("1")));
    assert!(!forced.visible && !forced.active && !forced.taskbar);
    assert_eq!(forced.position, Some(OFF_SCREEN));
    for other in [None, Some(OsStr::new("0")), Some(OsStr::new(""))] {
        let kept = shown.clone().automated(other);
        assert!(kept.visible && kept.active && kept.taskbar, "{other:?}");
        assert_eq!(kept.position, Some((10, 10)));
    }
    assert_eq!(HEADLESS_WINDOWS_VAR, "ATLAS_HEADLESS_WINDOWS");
}

fn icon(small: u8, large: u8) -> WindowIcon {
    let bytes = |s: u32| (s * s * 4) as usize;
    WindowIcon {
        small: IconPicture::new(WindowIcon::SMALL, vec![small; bytes(WindowIcon::SMALL)]).unwrap(),
        large: IconPicture::new(WindowIcon::LARGE, vec![large; bytes(WindowIcon::LARGE)]).unwrap(),
    }
}

/// LOGO-3: the configuration carries the icon, it reads back as given, the hidden window keeps
/// it, and the windowing library gets the small picture for the title bar and the large one for
/// the taskbar button.
#[test]
fn window_config_carries_an_icon() {
    assert_eq!((WindowIcon::SMALL, WindowIcon::LARGE), (32, 256));
    assert_eq!(WindowConfig::default().icon, None);
    let given = icon(7, 9);
    let config = WindowConfig {
        icon: Some(given.clone()),
        ..WindowConfig::default()
    };
    let back = config.icon.as_ref().unwrap();
    assert_eq!(back, &given);
    assert_eq!(back.small.side(), 32);
    assert_eq!(back.large.side(), 256);
    assert_eq!(back.small.rgba().len(), 32 * 32 * 4);
    assert!(back.small.rgba().iter().all(|&b| b == 7));
    assert_eq!(back.large.rgba().len(), 256 * 256 * 4);
    assert!(back.large.rgba().iter().all(|&b| b == 9));
    assert_eq!(config.clone().hidden().icon, Some(given), "hidden keeps it");
    let attrs = attributes(&config);
    assert!(attrs.window_icon.is_some(), "the title bar gets the icon");
    assert!(attributes(&WindowConfig::default()).window_icon.is_none());
    #[cfg(windows)]
    {
        assert!(format!("{attrs:?}").contains("taskbar_icon: Some"));
        let none = format!("{:?}", attributes(&WindowConfig::default()));
        assert!(none.contains("taskbar_icon: None"));
    }
}

#[test]
fn an_icon_picture_is_square_rgba() {
    assert_eq!(IconPicture::new(2, vec![1; 16]).unwrap().side(), 2);
    for (side, bytes) in [(2, 15), (2, 17), (0, 0), (3, 16)] {
        let error = IconPicture::new(side, vec![0; bytes]).unwrap_err();
        assert_eq!(
            error.code().to_string(),
            "ATL-PLATFORM-0002",
            "{side} {bytes}"
        );
    }
    let debug = format!("{:?}", IconPicture::new(1, vec![0; 4]).unwrap());
    assert_eq!(
        debug, "IconPicture { side: 1, .. }",
        "no bytes in a log line"
    );
}

/// Owner bug 2026-12-05 (the Hub had no icon in the taskbar): the windowing library adds the
/// taskbar button before it sends the icon, and the taskbar redraws the button (and reads the
/// icon) only when the title is set. A window with an icon in the taskbar gets its title set
/// once right after it is made; any other window is left alone, and nothing else is sent.
#[test]
fn a_taskbar_window_with_an_icon_redraws_its_button_once_made() {
    let titled = |config: &WindowConfig| {
        let mut sent = Vec::new();
        super::refresh_taskbar_button(config, |title| sent.push(title.to_owned()));
        sent
    };
    let start_screen = WindowConfig {
        title: "Atlas Studio".to_owned(),
        icon: Some(icon(1, 2)),
        ..WindowConfig::default()
    };
    assert_eq!(titled(&start_screen), vec!["Atlas Studio".to_owned()]);
    assert!(titled(&WindowConfig::default()).is_empty(), "no icon");
    assert!(titled(&start_screen.clone().hidden()).is_empty(), "hidden");
    let off_taskbar = WindowConfig {
        taskbar: false,
        ..start_screen.clone()
    };
    assert!(titled(&off_taskbar).is_empty(), "no taskbar button");
    let not_shown = WindowConfig {
        visible: false,
        ..start_screen
    };
    assert!(titled(&not_shown).is_empty(), "not shown");
    // The one window creation applies it to the window it just made.
    let code = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/window.rs"),
    )
    .unwrap();
    let create = code.split("fn create_window(").nth(1).unwrap_or("");
    let body = create.split("\n    }\n").next().unwrap_or("");
    assert!(body.contains("refresh_taskbar_button(&self.config"));
}

/// L-runtime-58: a window its app shows (a game, once its first picture is drawn) is created
/// hidden and gets no taskbar redraw when made (it gets it when shown). Only a window meant to be
/// shown may be shown, so the window of an automated run stays hidden whatever the app asks.
#[test]
fn a_window_its_app_shows_opens_hidden_and_only_a_visible_one_may_show() {
    use std::ffi::OsStr;
    assert!(!WindowConfig::default().shown_by_app);
    let game = WindowConfig {
        shown_by_app: true,
        icon: Some(icon(1, 2)),
        ..WindowConfig::default()
    };
    let attrs = attributes(&game);
    assert!(!attrs.visible, "created hidden");
    assert!(attrs.active, "it takes the focus when it shows");
    let mut sent = Vec::new();
    super::refresh_taskbar_button(&game, |title| sent.push(title.to_owned()));
    assert!(
        sent.is_empty(),
        "the button is redrawn when the window shows"
    );
    assert!(super::may_show(&game));
    assert!(super::may_show(&WindowConfig::default()));
    assert!(!super::may_show(&game.clone().hidden()), "hidden");
    let automated = game.automated(Some(OsStr::new("1")));
    assert!(automated.shown_by_app && !super::may_show(&automated));
}

/// The system sends no redraw requests to a window that is not shown or has no area: the loop
/// drives its frames until it shows, so a window its app shows gets its first frame hidden.
#[test]
fn a_window_is_driven_by_the_loop_until_it_shows() {
    assert!(super::driven(false, (1280, 720)));
    assert!(!super::driven(true, (1280, 720)));
    assert!(super::driven(true, (0, 720)));
    assert!(super::driven(true, (1280, 0)));
}

/// The cause fix: every window of the engine is made here, from the configuration after the
/// automated-run rule. One `create_window` call, and `run_window` applies the rule first.
#[test]
fn every_window_is_made_from_the_automated_configuration() {
    let text = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/window.rs"),
    )
    .unwrap();
    let code: String = text
        .lines()
        .map(|l| l.split("//").next().unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n");
    // The runner's own `self.create_window(` calls the one native call.
    let native =
        code.matches(".create_window(").count() - code.matches("self.create_window(").count();
    assert_eq!(native, 1, "one native window creation");
    assert!(code.contains(".create_window(attributes(&self.config))"));
    let run = code.split("pub fn run_window").nth(1).unwrap_or("");
    let body = run.split("\n}\n").next().unwrap_or("");
    assert!(body.contains(".automated("), "run_window applies the rule");
}
