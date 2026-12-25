//! An exported game holds the files its scripts name (L-assets-16): a sound an `.as` script plays
//! by a literal, and one a Lua script plays by a name it builds at run time that `pack.include`
//! of the settings declares, both play in a run of the pack; without the declaration the play is
//! a coded diagnostic that names the file and the setting.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::sync::Arc;

use atlas_assets::{EntryKind, PackReader};
use atlas_audio::{encode_wav16, Clip};
use atlas_cli::export::export_project_with;
use atlas_runtime::{run_source, ContentSource, PackSource, Writes};

use crate::export::Temp;

/// The project name of the fixture.
const GAME: &str = "voices";

/// A script that plays a sound named by a literal on its first tick.
const LITERAL: &str = "int runs = 0;
void tick() {
    runs += 1;
    if (runs == 1) {
        sound_play(\"sounds/door.wav\");
    }
}
";

/// A script that plays a sound whose name it builds on its second tick.
const BUILT: &str = r#"access = {}
runs = 0
local who = "hello"
function tick(e)
    runs = runs + 1
    if runs == 2 then
        sound_play("sounds/voices/" .. who .. ".wav")
    end
end
"#;

fn write(temp: &Temp, path: &str, bytes: impl AsRef<[u8]>) {
    let full = temp.path("game").join(path);
    std::fs::create_dir_all(full.parent().unwrap()).unwrap();
    std::fs::write(full, bytes).unwrap();
}

/// The pack of a project of the two scripts and their sounds, with the settings `settings`.
fn exported(temp: &Temp, settings: &str) -> Vec<u8> {
    write(
        temp,
        "project.atl",
        format!(
            "//! atlas project 1\n{{ name: \"{GAME}\", id: \"{GAME}-1\", engine_api: \"0.1..0.2\", trust: \"full\", \
             entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }}\n"
        ),
    );
    write(
        temp,
        "scenes/main.atl",
        "//! atlas scene 1\n{ entities: [\n    { id: \"ent_ears1\", transform: { position: [0.0, 0.0, 0.0] }, AudioListener: { volume: 1.0 } },\n] }\n",
    );
    write(
        temp,
        "settings.atl",
        format!("//! atlas settings 1\n{settings}\n"),
    );
    write(temp, "scripts/door.as", LITERAL);
    write(temp, "scripts/voice.lua", BUILT);
    let tone = (0..48_000).map(|n| if n / 24 % 2 == 0 { 0.5 } else { -0.5 });
    let clip = Clip::new(48_000, 1, tone.collect()).unwrap();
    for sound in ["sounds/door.wav", "sounds/voices/hello.wav"] {
        write(temp, sound, encode_wav16(&clip));
    }
    let dir = temp.path("game");
    export_project_with(&dir, &temp.preset("dist"), &temp.engine()).unwrap();
    std::fs::read(temp.path("dist").join(format!("{GAME}.atlaspack"))).unwrap()
}

/// The sound entries of `pack`.
fn sounds(pack: &[u8]) -> Vec<(String, EntryKind)> {
    let reader = PackReader::open("game", pack).unwrap();
    reader
        .entries()
        .filter(|e| e.path.starts_with("sounds/"))
        .map(|e| (e.path.clone(), e.kind))
        .collect()
}

/// The sounds that play after three ticks of a run of `pack`, and the diagnostics.
fn run(temp: &Temp, pack: Vec<u8>) -> (usize, Vec<String>) {
    let source: Arc<dyn ContentSource> = Arc::new(PackSource::open("game", pack).unwrap());
    let writes = Writes::User(temp.path("user"));
    let mut run = run_source(source, &writes, |_| {}).unwrap();
    for _ in 0..3 {
        run.step().unwrap();
    }
    let playing = run.audio_stats().map_or(0, |stats| stats.mix.playing);
    (playing, run.diagnostic_lines().unwrap())
}

#[test]
fn a_sound_a_script_names_plays_in_the_exported_pack() {
    let temp = Temp::new("script_names_declared");
    let pack = exported(&temp, "{ pack: { include: [\"sounds/voices/*.wav\"] } }");
    let cooked = |path: &str| (path.to_owned(), EntryKind::CookedSound);
    assert_eq!(
        sounds(&pack),
        [
            cooked("sounds/door.wav.sound"),
            cooked("sounds/voices/hello.wav.sound"),
        ]
    );
    let (playing, lines) = run(&temp, pack);
    assert!(lines.is_empty(), "{lines:?}");
    assert_eq!(playing, 2, "the literal and the built name");
}

#[test]
fn a_built_name_the_settings_do_not_declare_names_the_setting() {
    let temp = Temp::new("script_names_undeclared");
    let pack = exported(&temp, "{ }");
    assert_eq!(
        sounds(&pack),
        [("sounds/door.wav.sound".to_owned(), EntryKind::CookedSound)]
    );
    let (playing, lines) = run(&temp, pack);
    assert_eq!(playing, 1, "the literal plays");
    let found: Vec<&String> = lines
        .iter()
        .filter(|l| l.contains("ATL-PACK-0014"))
        .collect();
    assert_eq!(found.len(), 1, "{lines:?}");
    assert!(
        found[0].contains("`sounds/voices/hello.wav`") && found[0].contains("pack.include"),
        "{lines:?}"
    );
}
