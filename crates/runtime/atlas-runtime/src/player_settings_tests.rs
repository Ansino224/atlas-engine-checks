//! The settings file of the person who plays an exported game (RR-2): what it keeps, what it
//! forgives, and which runs read it. Every file is in a temporary user folder.

use std::path::{Path, PathBuf};

use atlas_config::{Layer, Value};
use atlas_platform::{Dialogs, FakeDialogs};

use super::{PlayerSettings, BAD_SETTINGS_FILE, MAX_BYTES, MAX_LINES, MAX_TEXT, SETTINGS_FILE};
use crate::content::tests::{manifest, pack_with, Folder, TWO};
use crate::project_main::{run_loaded_reported, RunArgs};
use crate::runner_main::{run_parsed, RunnerArgs, RunnerEnv};

/// What a project says to let the person keep every setting.
const KEEPS: &str = "player_settings: { enabled: true },"; // fixed: the fields of a test's project

/// The settings of a project that sets `fields` and lets the person keep every setting.
fn project(fields: &str) -> PlayerSettings {
    asking(&format!("{KEEPS} {fields}"))
}

/// The settings of a project that sets `fields`, and nothing else.
fn asking(fields: &str) -> PlayerSettings {
    let text = format!("//! atlas settings 1\n{{ {fields} }}\n");
    PlayerSettings::of_project("settings.atl", Some(&text)).unwrap()
}

/// The settings kept in a folder of their own, whose file holds `text` if any; the lines said.
fn kept(tag: &str, text: Option<&str>) -> (Folder, PlayerSettings, Vec<String>) {
    let folder = Folder::new(tag);
    if let Some(text) = text {
        folder.write(SETTINGS_FILE, text);
    }
    let settings = project("");
    let lines = settings.keep_in(&folder.path().join(SETTINGS_FILE));
    (folder, settings, lines)
}

fn read(folder: &Folder, file: &str) -> Option<String> {
    std::fs::read_to_string(folder.path().join(file)).ok()
}

/// Every file under `dir`, with its bytes.
fn files(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            out.extend(files(&path));
        } else {
            out.push((path.clone(), std::fs::read(&path).unwrap()));
        }
    }
    out.sort();
    out
}

/// An exported game: `keeper.exe` with its pack, and a user folder.
struct Game {
    dist: Folder,
    user: Folder,
}

impl Game {
    /// A game whose developer lets the person keep every setting.
    fn new(tag: &str) -> Self {
        Self::asking(tag, KEEPS)
    }

    /// A game whose project settings are `fields`.
    fn asking(tag: &str, fields: &str) -> Self {
        let builder = Folder::project(&format!("{tag}-builder"), TWO);
        builder.write(
            "settings.atl",
            &format!("//! atlas settings 1\n{{ {fields} }}\n"),
        );
        let dist = Folder::new(&format!("{tag}-dist"));
        let pack = pack_with(builder.path(), manifest(&[]));
        std::fs::write(dist.path().join("keeper.atlaspack"), pack).unwrap();
        Self {
            dist,
            user: Folder::new(&format!("{tag}-user")),
        }
    }

    /// Plays three ticks with `args`, after `person` did something with the settings; the lines.
    fn play(&self, args: &RunnerArgs, person: impl FnOnce(&PlayerSettings)) -> Vec<String> {
        let env = RunnerEnv {
            exe: self.dist.path().join("keeper.exe"),
            user_base: Ok(self.user.path().to_owned()),
        };
        let mut lines = Vec::new();
        let mut dialogs = Dialogs::new(FakeDialogs::new());
        let code = run_parsed(
            args,
            &env,
            &mut dialogs,
            |_| {},
            |run, _, out| {
                person(&run.player_settings());
                let args = RunArgs {
                    frames: Some(3),
                    ..RunArgs::default()
                };
                run_loaded_reported(run, &args, &mut || None, &mut |_| {}, out)
            },
            &mut |line| lines.push(line),
        );
        assert_eq!(code, 0, "{lines:?}");
        lines
    }

    fn file(&self, name: &str) -> PathBuf {
        self.user.path().join("keeper").join(name)
    }
}

#[test]
fn a_game_that_does_not_ask_leaves_the_disk_untouched() {
    let own = "//! atlas config 1\n{ audio: { volume: { music: 0.5 } } }\n";
    for (tag, fields) in [
        ("off", ""),
        ("off-said", "player_settings: { enabled: false }"),
        (
            "off-list",
            "player_settings: { keep: [\"audio.volume.music\"] }",
        ),
        ("off-none", "player_settings: { enabled: true, keep: [] }"),
    ] {
        let game = Game::asking(tag, fields);
        let change = |s: &PlayerSettings| {
            assert!((s.number("audio.volume.music") - 1.0).abs() < 1e-9);
            assert!(s.set("audio.volume.music", 0.25), "it holds for the run");
            assert!((s.number("audio.volume.music") - 0.25).abs() < 1e-9);
        };
        game.play(&RunnerArgs::default(), change);
        // Not one file, nor a folder: the log of a run that ended well goes too (RR-26).
        assert_eq!(std::fs::read_dir(game.user.path()).unwrap().count(), 0);
        std::fs::create_dir_all(game.user.path().join("keeper")).unwrap();
        // A file somebody left there is not read, renamed nor written, whatever it holds.
        for text in [own, "not settings"] {
            std::fs::write(game.file(SETTINGS_FILE), text).unwrap();
            let lines = game.play(&RunnerArgs::default(), change);
            assert!(
                lines.iter().all(|l| !l.contains(SETTINGS_FILE)),
                "{lines:?}"
            );
            let now = std::fs::read_to_string(game.file(SETTINGS_FILE)).unwrap();
            assert_eq!(now, text, "{tag}");
            assert!(!game.file(BAD_SETTINGS_FILE).exists(), "{tag}");
        }
        // Not even the folder is made.
        let folder = Folder::new(tag);
        let place = folder.path().join("keeper").join(SETTINGS_FILE);
        let settings = asking(fields);
        assert!(settings.keep_in(&place).is_empty());
        change(&settings);
        settings.lock().debounce = atlas_config::SaveDebounce::new(
            std::time::Duration::ZERO,
            std::time::Duration::from_hours(1),
        );
        settings.lock().debounce.mark(std::time::Duration::ZERO);
        assert_eq!((settings.save_due(), settings.save()), (None, None));
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
    }
}

#[test]
fn a_setting_outside_the_list_is_not_read_nor_written() {
    let folder = Folder::new("list");
    let place = folder.path().join(SETTINGS_FILE);
    let game = || {
        asking(
            "player_settings: { enabled: true, keep: [\"audio.volume.music\", \"display.mode\"] }, \
             display: { fps_cap: 60 }",
        )
    };
    // A change of one that is not listed holds for the run and makes no file.
    let settings = game();
    assert!(settings.keep_in(&place).is_empty());
    assert!(settings.set("display.fps_cap", 30.0));
    assert_eq!(settings.get("display.fps_cap"), Some(Value::Int(30)));
    assert_eq!(settings.save(), None);
    assert!(read(&folder, SETTINGS_FILE).is_none());
    // One a person wrote by hand is left out with a line; the listed one beside it is taken.
    let text = "//! atlas config 1\n{ display: { fps_cap: 500, width: 1 }, audio: { volume: { music: 0.5 } } }\n";
    folder.write(SETTINGS_FILE, text);
    let settings = game();
    let lines = settings.keep_in(&place);
    assert_eq!(lines.len(), 2, "{lines:?}");
    for (line, key) in lines.iter().zip(["display.fps_cap", "display.width"]) {
        assert!(
            line.contains(&format!("`{key}` is left out")) && line.contains("does not keep"),
            "{line}"
        );
    }
    assert_eq!(settings.get("display.fps_cap"), Some(Value::Int(60)));
    assert_eq!(settings.get("display.width"), Some(Value::Int(1280)));
    assert!((settings.number("audio.volume.music") - 0.5).abs() < 1e-9);
    // Nor is it written with the listed ones.
    assert!(settings.set("display.fps_cap", 30.0));
    assert!(settings.set("display.mode", "maximized"));
    assert_eq!(settings.save(), None);
    let now = read(&folder, SETTINGS_FILE).unwrap();
    assert!(
        now.contains("maximized") && now.contains("0.5") && !now.contains("fps_cap"),
        "{now}"
    );
    assert_eq!(read(&folder, BAD_SETTINGS_FILE).as_deref(), Some(text));
    let next = game();
    assert!(next.keep_in(&place).is_empty());
    assert_eq!(next.get("display.fps_cap"), Some(Value::Int(60)));
    assert_eq!(next.text("display.mode"), "maximized");
}

#[test]
fn what_a_person_chose_is_there_at_the_next_start() {
    let game = Game::new("chosen");
    let person = RunnerArgs::default();
    game.play(&person, |s| {
        assert!(s.set("display.mode", "borderless"));
        assert!(s.set("display.monitor", "DISPLAY2"));
        assert!(s.set("display.width", 1920_i64));
        assert!(s.set("display.height", 1080.0));
        assert!(s.set("display.vsync", "off"));
        assert!(s.set("display.fps_cap", 144.0));
        assert!(s.set("audio.volume.music", 0.25));
    });
    game.play(&person, |s| {
        assert_eq!(s.text("display.mode"), "borderless");
        assert_eq!(s.text("display.monitor"), "DISPLAY2");
        assert_eq!(s.get("display.width"), Some(Value::Int(1920)));
        assert_eq!(s.get("display.height"), Some(Value::Int(1080)));
        assert_eq!(s.text("display.vsync"), "off");
        assert!((s.number("display.fps_cap") - 144.0).abs() < 1e-9);
        assert!((s.number("audio.volume.music") - 0.25).abs() < 1e-9);
        assert!((s.number("audio.volume.master") - 1.0).abs() < 1e-9);
    });
}

#[test]
fn settings_are_written_only_to_the_user_folder() {
    let game = Game::new("place");
    let before = files(game.dist.path());
    game.play(&RunnerArgs::default(), |_| {});
    assert!(
        !game.file(SETTINGS_FILE).exists(),
        "a person who chose nothing"
    );
    game.play(&RunnerArgs::default(), |s| {
        assert!(s.set("audio.volume.master", 0.5));
    });
    assert_eq!(files(game.dist.path()), before, "nothing beside the game");
    let of_the_game = game.user.path().join("keeper");
    let settings: Vec<_> = files(game.user.path())
        .into_iter()
        .filter(|(path, _)| path.extension().is_some_and(|e| e == "atl"))
        .collect();
    assert_eq!(settings.len(), 1);
    assert_eq!(settings[0].0, of_the_game.join(SETTINGS_FILE));
}

#[test]
fn a_damaged_settings_file_starts_with_defaults_and_is_kept_aside() {
    let whole = "//! atlas config 1\n{ display: { mode: \"maximized\" }, audio: { volume: { music: 0.5 } } }\n";
    for (tag, damaged) in [
        ("cut", &whole.as_bytes()[..whole.len() / 2]),
        ("empty", b"".as_slice()),
        ("zeros", [0_u8; 300].as_slice()),
        ("binary", [0xff_u8, 0xfe, 0x00, 0x80].as_slice()),
        ("other", b"//! atlas scene 1\n{ entities: [] }\n".as_slice()),
        ("list", b"//! atlas config 1\n[1, 2]\n".as_slice()),
    ] {
        let game = Game::new(tag);
        std::fs::create_dir_all(game.user.path().join("keeper")).unwrap();
        std::fs::write(game.file(BAD_SETTINGS_FILE), "an older one").unwrap();
        std::fs::write(game.file(SETTINGS_FILE), damaged).unwrap();
        let lines = game.play(&RunnerArgs::default(), |s| {
            assert_eq!(s.text("display.mode"), "windowed", "{tag}");
            assert!((s.number("audio.volume.music") - 1.0).abs() < 1e-9);
            assert!(s.set("audio.volume.master", 0.75));
        });
        let said: Vec<_> = lines.iter().filter(|l| l.contains("damaged")).collect();
        assert_eq!(said.len(), 1, "{tag}: {lines:?}");
        assert!(said[0].contains(BAD_SETTINGS_FILE), "{}", said[0]);
        // The last one is kept, and the next start has the new choice.
        let aside = std::fs::read(game.file(BAD_SETTINGS_FILE)).unwrap();
        assert_eq!(aside, damaged, "{tag}");
        let lines = game.play(&RunnerArgs::default(), |s| {
            assert!((s.number("audio.volume.master") - 0.75).abs() < 1e-9);
        });
        assert!(
            lines.iter().all(|l| !l.contains(SETTINGS_FILE)),
            "{lines:?}"
        );
    }
}

#[test]
fn a_file_too_large_to_be_ours_is_put_aside() {
    let limit = usize::try_from(MAX_BYTES).unwrap();
    let head = "//! atlas config 1\n{ audio: { volume: { music: 0.5 } } }\n//";
    let sized = |bytes: usize| format!("{head}{}\n", "x".repeat(bytes - head.len() - 1));
    let (_folder, settings, lines) = kept("fits", Some(&sized(limit)));
    assert_eq!(lines, Vec::<String>::new());
    assert!((settings.number("audio.volume.music") - 0.5).abs() < 1e-9);
    let (folder, settings, lines) = kept("large", Some(&sized(limit + 1)));
    assert!(
        lines.len() == 1 && lines[0].contains("larger than"),
        "{lines:?}"
    );
    assert!((settings.number("audio.volume.music") - 1.0).abs() < 1e-9);
    assert!(read(&folder, SETTINGS_FILE).is_none());
    assert_eq!(read(&folder, BAD_SETTINGS_FILE), Some(sized(limit + 1)));
}

#[test]
fn an_out_of_range_value_falls_back_to_its_default() {
    let text = "//! atlas config 1\n{ display: { mode: \"sideways\", width: 0, height: 900.0, vsync: 3, \
                fps_cap: [60], monitor: null }, audio: { volume: { master: 1.5, music: 0.5, other: 1 } }, \
                gone: { key: true }, display_mode: \"windowed\" }\n";
    let (folder, settings, lines) = kept("range", Some(text));
    // The good ones are taken, one by one.
    assert_eq!(settings.get("display.height"), Some(Value::Int(900)));
    assert!((settings.number("audio.volume.music") - 0.5).abs() < 1e-9);
    // The wrong ones are the defaults, each with its line.
    assert_eq!(settings.text("display.mode"), "windowed");
    assert_eq!(settings.get("display.width"), Some(Value::Int(1280)));
    assert_eq!(settings.text("display.vsync"), "on");
    assert_eq!(settings.text("display.monitor"), "current");
    assert_eq!(settings.get("display.fps_cap"), Some(Value::Int(0)));
    assert!((settings.number("audio.volume.master") - 1.0).abs() < 1e-9);
    let wrong = [
        "display.mode",
        "display.width",
        "display.vsync",
        "display.fps_cap",
        "display.monitor",
        "audio.volume.master",
        "audio.volume.other",
        "gone.key",
        "display_mode",
    ];
    assert_eq!(lines.len(), wrong.len(), "{lines:?}");
    for key in wrong {
        let named = format!("`{key}` is left out");
        assert_eq!(
            lines.iter().filter(|l| l.contains(&named)).count(),
            1,
            "{key}: {lines:?}"
        );
    }
    // Reading changes no file; the first write keeps what was not taken aside.
    assert_eq!(read(&folder, SETTINGS_FILE).as_deref(), Some(text));
    assert!(read(&folder, BAD_SETTINGS_FILE).is_none());
    assert!(settings.set("display.mode", "maximized"));
    assert_eq!(settings.save(), None);
    assert_eq!(read(&folder, BAD_SETTINGS_FILE).as_deref(), Some(text));
    let now = read(&folder, SETTINGS_FILE).unwrap();
    assert!(!now.contains("gone") && now.contains("maximized"), "{now}");
    let again = project("");
    assert!(again.keep_in(&folder.path().join(SETTINGS_FILE)).is_empty());
    assert_eq!(again.get("display.height"), Some(Value::Int(900)));
    assert_eq!(again.text("display.mode"), "maximized");
}

#[test]
fn a_newer_file_gives_what_is_known_of_it_and_is_kept_aside() {
    let text = "//! atlas config 2\n{ display: { mode: \"borderless\", hologram: 3 } }\n";
    let (folder, settings, lines) = kept("newer", Some(text));
    assert_eq!(settings.text("display.mode"), "borderless");
    assert!(
        lines[0].contains("newer version") && lines[1].contains("`display.hologram`"),
        "{lines:?}"
    );
    assert!(settings.set("display.fps_cap", 60.0));
    assert_eq!(settings.save(), None);
    assert_eq!(read(&folder, BAD_SETTINGS_FILE).as_deref(), Some(text));
    let now = read(&folder, SETTINGS_FILE).unwrap();
    assert!(now.starts_with("//! atlas config 1\n"), "{now}");
    assert!(
        now.contains("borderless") && now.contains("fps_cap: 60"),
        "{now}"
    );
    // A second write leaves the one aside alone.
    assert!(settings.set("display.fps_cap", 61.0));
    assert_eq!(settings.save(), None);
    assert_eq!(read(&folder, BAD_SETTINGS_FILE).as_deref(), Some(text));
}

#[test]
fn a_flooded_file_says_a_few_lines() {
    let keys: Vec<String> = (0..500).map(|i| format!("  k{i}: 1,")).collect();
    let text = format!("//! atlas config 1\n{{\n{}\n}}\n", keys.join("\n"));
    let (_folder, _settings, lines) = kept("flood", Some(&text));
    assert_eq!(lines.len(), MAX_LINES + 1);
    assert!(lines[MAX_LINES].contains("484 more"), "{lines:?}");
}

#[test]
fn a_file_that_cannot_be_read_is_never_replaced() {
    let folder = Folder::new("unreadable");
    // A folder in the place of the file cannot be read or renamed over.
    let place = folder.path().join(SETTINGS_FILE);
    std::fs::create_dir_all(place.join("inside")).unwrap();
    let settings = project("");
    let lines = settings.keep_in(&place);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("keeps no change"), "{lines:?}");
    assert!(settings.set("audio.volume.master", 0.5));
    assert_eq!(settings.save(), None);
    assert!(place.join("inside").is_dir());
    // A damaged file that cannot be put aside stays as it is too.
    let folder = Folder::new("stuck");
    folder.write(SETTINGS_FILE, "not settings");
    std::fs::create_dir_all(folder.path().join(BAD_SETTINGS_FILE).join("inside")).unwrap();
    let settings = project("");
    let lines = settings.keep_in(&folder.path().join(SETTINGS_FILE));
    assert!(lines[0].contains("cannot be put aside"), "{lines:?}");
    assert!(settings.set("audio.volume.master", 0.5));
    assert_eq!(settings.save(), None);
    assert_eq!(
        read(&folder, SETTINGS_FILE).as_deref(),
        Some("not settings")
    );
}

#[test]
fn a_write_that_fails_says_so_and_the_next_one_keeps_everything() {
    let folder = Folder::new("full");
    let settings = project("");
    let place = folder.path().join("keeper").join(SETTINGS_FILE);
    assert!(settings.keep_in(&place).is_empty());
    folder.write("keeper", "a file where the folder of the game goes");
    assert!(settings.set("display.mode", "maximized"));
    let line = settings.save().unwrap();
    assert!(line.contains("cannot be written"), "{line}");
    std::fs::remove_file(folder.path().join("keeper")).unwrap();
    assert_eq!(settings.save(), None);
    assert!(std::fs::read_to_string(&place)
        .unwrap()
        .contains("maximized"));
}

#[test]
fn a_person_may_choose_the_engine_default_over_the_project() {
    let folder = Folder::new("default");
    let place = folder.path().join(SETTINGS_FILE);
    let game = || project("display: { mode: \"borderless\" }, audio: { volume: { music: 0.5 } }");
    let settings = game();
    assert!(settings.keep_in(&place).is_empty());
    assert_eq!(settings.text("display.mode"), "borderless", "the project's");
    assert!(settings.set("display.mode", "windowed"));
    assert_eq!(settings.save(), None);
    let next = game();
    assert!(next.keep_in(&place).is_empty());
    assert_eq!(next.text("display.mode"), "windowed");
    // Only what the person chose is in the file: a new version of the game may change the rest.
    let held = next.lock().config.layer_values(Layer::User);
    assert_eq!(held.len(), 1);
    assert!((next.number("audio.volume.music") - 0.5).abs() < 1e-9);
}

#[test]
fn the_words_a_person_wrote_in_the_file_stay() {
    let text =
        "//! atlas config 1\n// my own\n{\n  audio: { volume: { music: 0.5 } }, // quiet\n}\n";
    let (folder, settings, lines) = kept("words", Some(text));
    assert!(lines.is_empty(), "{lines:?}");
    // The value it has is no change.
    assert!(settings.set("audio.volume.music", 0.5));
    assert_eq!((settings.changes(), settings.save()), (0, None));
    assert_eq!(read(&folder, SETTINGS_FILE).as_deref(), Some(text));
    assert!(settings.set("audio.volume.music", 0.25));
    assert_eq!((settings.changes(), settings.save()), (1, None));
    let now = read(&folder, SETTINGS_FILE).unwrap();
    assert!(
        now.contains("// my own") && now.contains("// quiet") && now.contains("0.25"),
        "{now}"
    );
    assert!(read(&folder, BAD_SETTINGS_FILE).is_none());
}

#[test]
fn a_value_that_is_wrong_is_refused_and_nothing_changes() {
    let settings = project("");
    for (key, value) in [
        ("display.mode", Value::from("sideways")),
        ("display.mode", Value::from(1_i64)),
        ("display.width", Value::from(0.0)),
        ("display.width", Value::from(800.5)),
        ("display.width", Value::from(f64::NAN)),
        ("display.width", Value::from(f64::INFINITY)),
        ("display.monitor", Value::from("m".repeat(MAX_TEXT + 1))),
        ("audio.volume.music", Value::from(f64::NAN)),
        ("audio.volume.music", Value::from(-0.01)),
        ("audio.volume.music", Value::from("loud")),
        ("audio.volume", Value::from(1.0)),
        ("render.scale", Value::from(1.0)),
    ] {
        assert!(!settings.takes(key, value.clone()), "{key} {value:?}");
        assert!(!settings.set(key, value.clone()), "{key} {value:?}");
    }
    assert_eq!(settings.changes(), 0);
    assert!(settings.takes("display.monitor", "m".repeat(MAX_TEXT)));
    assert_eq!(settings.text("display.monitor"), "current");
    assert_eq!(settings.get("render.scale"), None);
}

#[test]
fn a_change_is_written_once_it_waited_and_not_before() {
    let (folder, settings, _) = kept("waits", None);
    assert!(settings.set("audio.volume.music", 0.5));
    assert_eq!(settings.save_due(), None);
    assert!(read(&folder, SETTINGS_FILE).is_none(), "too early");
    // The change is as old as the quiet time.
    settings.lock().debounce = atlas_config::SaveDebounce::new(
        std::time::Duration::ZERO,
        std::time::Duration::from_hours(1),
    );
    settings.lock().debounce.mark(std::time::Duration::ZERO);
    assert_eq!(settings.save_due(), None);
    assert!(read(&folder, SETTINGS_FILE).unwrap().contains("0.5"));
    std::fs::remove_file(folder.path().join(SETTINGS_FILE)).unwrap();
    assert_eq!(settings.save_due(), None);
    assert!(read(&folder, SETTINGS_FILE).is_none(), "written once");
}

#[test]
fn a_run_of_no_person_ignores_the_file_and_forgets_its_changes() {
    let game = Game::new("nobody");
    let text = "//! atlas config 1\n{ audio: { volume: { music: 0.5 } } }\n";
    std::fs::create_dir_all(game.user.path().join("keeper")).unwrap();
    std::fs::write(game.file(SETTINGS_FILE), text).unwrap();
    for args in [
        RunnerArgs {
            headless: true,
            ..RunnerArgs::default()
        },
        RunnerArgs {
            frames: Some(3),
            ..RunnerArgs::default()
        },
    ] {
        game.play(&args, |s| {
            assert!((s.number("audio.volume.music") - 1.0).abs() < 1e-9);
            assert!(s.set("audio.volume.music", 0.75));
        });
    }
    assert_eq!(
        std::fs::read_to_string(game.file(SETTINGS_FILE)).unwrap(),
        text
    );
    // A run of a project folder has no such file at all.
    let folder = Folder::project("nobody-folder", TWO);
    let mut run = crate::run_project(folder.path(), |_| {}).unwrap();
    let before = files(folder.path());
    run.keep_player_settings();
    assert!(run.player_settings().set("audio.volume.music", 0.75));
    assert_eq!(run.player_settings().save(), None);
    assert_eq!(files(folder.path()), before);
}

/// A script's options screen in a run: what it changes is the run's setting after the call, and
/// the sound follows it, in a project that keeps no settings as this one.
#[cfg(feature = "scripts")]
#[test]
fn a_script_changes_the_settings_of_the_run() {
    let folder = Folder::project("script", TWO);
    folder.write(
        "scripts/options.as",
        "void tick() {
            if (setting_is(\"display.mode\", \"windowed\")) {
                setting_set_text(\"display.mode\", \"borderless\");
                setting_set_number(\"audio.volume.music\", setting_number(\"audio.volume.music\") / 4);
            }
        }",
    );
    let mut run = crate::run_project(folder.path(), |_| {}).unwrap();
    let settings = run.player_settings();
    assert_eq!(settings.text("display.mode"), "windowed");
    run.step().unwrap();
    run.step().unwrap();
    assert_eq!(settings.text("display.mode"), "borderless");
    assert!((settings.number("audio.volume.music") - 0.25).abs() < 1e-9);
    #[cfg(feature = "audio")]
    assert_eq!(
        settings.volumes().map(f32::to_bits),
        [1.0_f32, 0.25, 1.0].map(f32::to_bits)
    );
}

/// RR-26: a game that gains an id starts with what its player chose before; the old file is only
/// read.
#[test]
fn a_game_that_gains_an_id_keeps_the_choices_of_its_player() {
    let folder = Folder::new("gains");
    let old = folder.path().join("keeper").join(SETTINGS_FILE);
    let new = folder.path().join("keeper-1").join(SETTINGS_FILE);
    let first = project("");
    first.take_old(&new, &old);
    assert!(!new.exists(), "there was none");
    assert!(first.keep_in(&old).is_empty());
    assert!(first.set("audio.volume.music", 0.25));
    assert_eq!(first.save(), None);
    let text = std::fs::read(&old).unwrap();
    let off = asking("");
    off.take_old(&new, &old);
    assert!(!new.exists(), "a game that keeps no settings");
    let next = project("");
    next.take_old(&new, &old);
    assert!(next.keep_in(&new).is_empty());
    assert!((next.number("audio.volume.music") - 0.25).abs() < 1e-9);
    assert!(next.set("audio.volume.music", 0.5));
    assert_eq!(next.save(), None);
    // What it chose since is not replaced.
    let last = project("");
    last.take_old(&new, &old);
    assert!(last.keep_in(&new).is_empty());
    assert!((last.number("audio.volume.music") - 0.5).abs() < 1e-9);
    assert_eq!(std::fs::read(&old).unwrap(), text);
}
