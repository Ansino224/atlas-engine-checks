//! The settings a person may change (`display.*`, `audio.volume.*`) as a project sets them.

use atlas_config::Layer;

use crate::player_settings::player_specs;
use crate::settings::{check_section, settings_catalogue};
use crate::{kept_player_settings_of, player_settings_of, preload_sounds_of};

fn of(body: &str) -> atlas_core::Result<atlas_config::Config> {
    player_settings_of(
        "settings.atl",
        Some(&format!("//! atlas settings 1\n{body}\n")),
    )
}

#[test]
fn the_window_settings_are_those_of_the_platform() {
    let platform = atlas_config::Config::new(atlas_platform::display_specs()).unwrap();
    let ours = player_specs();
    let window: Vec<_> = ours
        .iter()
        .filter(|s| s.key().starts_with("display."))
        .collect();
    assert_eq!(window.len(), 6);
    for spec in window {
        let theirs = platform.spec(spec.key()).unwrap();
        assert_eq!(
            format!("{spec:?}"),
            format!("{theirs:?}"),
            "{}",
            spec.key()
        );
    }
}

#[test]
fn a_project_without_these_settings_has_the_defaults() {
    for config in [
        player_settings_of("settings.atl", None).unwrap(),
        of("{ }").unwrap(),
        of("{ display: { aspect_min: 1 }, audio: { preload: [] } }").unwrap(),
    ] {
        assert!(config.layer_values(Layer::Project).is_empty());
        assert_eq!(config.get_text("display.mode"), Some("windowed"));
        assert_eq!(config.get_int("display.width"), Some(1280));
        assert_eq!(config.get_float("audio.volume.master"), Some(1.0));
    }
}

#[test]
fn a_project_sets_what_the_game_starts_with() {
    let config = of("{ display: { mode: \"exclusive\", monitor: \"DISPLAY2\", width: 16384, \
         height: 1, vsync: \"mailbox\", fps_cap: 10000 }, \
         audio: { volume: { master: 0, music: 0.25, effects: 1 } } }")
    .unwrap();
    assert_eq!(config.layer_values(Layer::Project).len(), 9);
    assert_eq!(config.get_text("display.mode"), Some("exclusive"));
    assert_eq!(config.get_text("display.monitor"), Some("DISPLAY2"));
    assert_eq!(config.get_int("display.width"), Some(16384));
    assert_eq!(config.get_int("display.height"), Some(1));
    assert_eq!(config.get_text("display.vsync"), Some("mailbox"));
    assert_eq!(config.get_int("display.fps_cap"), Some(10000));
    assert_eq!(config.get_float("audio.volume.master"), Some(0.0));
    assert_eq!(config.get_float("audio.volume.music"), Some(0.25));
    assert_eq!(config.get_float("audio.volume.effects"), Some(1.0));
}

#[test]
fn a_bad_value_names_its_key_and_what_it_must_be() {
    for (body, key, code, reason) in [
        ("{ display: 3 }", "`display`", "0051", "a struct"),
        (
            "{ display: { mode: \"wide\" } }",
            "`display.mode`",
            "0051",
            "one of `windowed`, `maximized`, `borderless`, `exclusive`",
        ),
        (
            "{ display: { width: 0 } }",
            "`display.width`",
            "0051",
            "a whole number from 1 to 16384",
        ),
        (
            "{ display: { height: 16385 } }",
            "`display.height`",
            "0051",
            "a whole number from 1 to 16384",
        ),
        (
            "{ display: { width: 800.5 } }",
            "`display.width`",
            "0051",
            "a whole number",
        ),
        (
            "{ display: { monitor: 2 } }",
            "`display.monitor`",
            "0051",
            "must be text",
        ),
        (
            "{ display: { fps_cap: \"60\" } }",
            "`display.fps_cap`",
            "0051",
            "a whole number from 0 to 10000",
        ),
        (
            "{ audio: { volume: 1 } }",
            "`audio.volume`",
            "0034",
            "a struct",
        ),
        (
            "{ audio: { volume: { voice: 1 } } }",
            "`audio.volume.voice`",
            "0034",
            "master, music and effects",
        ),
        (
            "{ audio: { volume: { music: 1.01 } } }",
            "`audio.volume.music`",
            "0034",
            "a number from 0 to 1",
        ),
    ] {
        let error = of(body).unwrap_err();
        assert_eq!(
            error.code().to_string(),
            format!("ATL-PROJECT-{code}"),
            "{body}"
        );
        let text = error.to_string();
        assert!(text.contains(key) && text.contains(reason), "{text}");
    }
}

#[test]
fn the_catalogue_and_the_section_check_hold_them() {
    let catalogue = settings_catalogue().unwrap();
    for spec in player_specs() {
        assert!(catalogue.spec(spec.key()).is_some(), "{}", spec.key());
    }
    let check = |body: &str, key: &str| {
        check_section("s.atl", &format!("//! atlas settings 1\n{body}\n"), key)
    };
    assert!(check("{ display: { mode: \"maximized\" } }", "display.mode").is_ok());
    assert!(check("{ display: { mode: \"no\" } }", "display.mode").is_err());
    assert!(check("{ display: { aspect_min: 99 } }", "display.aspect_min").is_err());
    assert!(check("{ audio: { volume: { music: 0.5 } } }", "audio.volume.music").is_ok());
    assert!(check("{ audio: { volume: { music: 5 } } }", "audio.volume.music").is_err());
    assert!(check("{ audio: { preload: 1 } }", "audio.preload").is_err());
    // The volumes are not a key the list of sounds refuses.
    let text = "//! atlas settings 1\n{ audio: { preload: [\"a.wav\"], volume: { music: 0 } } }\n";
    assert_eq!(preload_sounds_of("s.atl", text).unwrap(), ["a.wav"]);
}

fn kept(body: &str) -> atlas_core::Result<Vec<String>> {
    kept_player_settings_of(
        "settings.atl",
        Some(&format!("//! atlas settings 1\n{body}\n")),
    )
}

#[test]
fn a_game_keeps_no_settings_until_its_project_asks() {
    assert!(kept_player_settings_of("settings.atl", None)
        .unwrap()
        .is_empty());
    for body in [
        "{ }",
        "{ player_settings: { } }",
        "{ player_settings: { enabled: false } }",
        "{ player_settings: { keep: [\"display.mode\"] } }",
        "{ player_settings: { enabled: false, keep: [\"display.mode\"] } }",
        "{ player_settings: { enabled: true, keep: [] } }",
    ] {
        assert!(kept(body).unwrap().is_empty(), "{body}");
    }
    let every: Vec<String> = player_specs().iter().map(|s| s.key().to_owned()).collect();
    assert_eq!(every.len(), 9);
    assert_eq!(
        kept("{ player_settings: { enabled: true } }").unwrap(),
        every
    );
    assert_eq!(
        kept("{ player_settings: { enabled: true, keep: [\"display.mode\", \"audio.volume.music\"] } }")
            .unwrap(),
        ["display.mode", "audio.volume.music"]
    );
}

#[test]
fn a_bad_list_of_kept_settings_names_its_place() {
    for (body, place, reason) in [
        ("{ player_settings: true }", "`player_settings`", "a struct"),
        (
            "{ player_settings: { enabled: 1 } }",
            "`player_settings.enabled`",
            "true or false",
        ),
        (
            "{ player_settings: { keep: \"display.mode\" } }",
            "`player_settings.keep`",
            "a list",
        ),
        (
            "{ player_settings: { keep: [\"display.mode\", \"render.scale\"] } }",
            "`player_settings.keep[1]`",
            "audio.volume.effects",
        ),
        (
            "{ player_settings: { keep: [1] } }",
            "`player_settings.keep[0]`",
            "one of",
        ),
        (
            "{ player_settings: { keep: [\"display.mode\", \"display.mode\"] } }",
            "`player_settings.keep[1]`",
            "twice",
        ),
        (
            "{ player_settings: { save: true } }",
            "`player_settings.save`",
            "unknown key",
        ),
    ] {
        let error = kept(body).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-PROJECT-0053", "{body}");
        let text = error.to_string();
        assert!(text.contains(place) && text.contains(reason), "{text}");
        let text = format!("//! atlas settings 1\n{body}\n");
        assert!(check_section("s.atl", &text, "player_settings.enabled").is_err());
    }
    let catalogue = settings_catalogue().unwrap();
    assert_eq!(catalogue.get_bool("player_settings.enabled"), Some(false));
    assert!(catalogue.spec("player_settings.keep").is_some());
}
