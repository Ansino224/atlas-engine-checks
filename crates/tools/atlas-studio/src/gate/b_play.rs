//! The Play stages of the Gate B chain, in the Studio with no window: a script and a texture
//! changed on disk act in the running game with no restart, and a script's runtime error is read in
//! the console with its file and line, then stopped, fixed and played again.
//!
//! What acts is seen, not assumed: the changed script tells the speed the platform really moves at,
//! and the texture is counted in the pictures the run sends to the Game panel. The sample draws no
//! picture file, so the chain places a panel with one in the edited scene, never in its file.

use std::path::Path;
use std::time::{Duration, Instant};

use atlas_core::Result;
use atlas_reflect::Value;

use super::b::stage_error;
use super::in_process::InProcess;
use super::stages::open_studio;
use super::{Ctx, Done};
use crate::play::{Launcher, PlayEvent, PlayMode, PlayState, ProcessLauncher};
use crate::project::{obj, text};
use crate::session::Session;
use crate::shell::Studio;

/// The script the chain changes.
const SCRIPT: &str = "scripts/platform.as"; // fixed: the script the design names
/// The texture the chain changes.
const TEXTURE: &str = "gate_panel.png"; // fixed: a file no sample has
/// The model that shows it: a square of 4 m that faces the camera.
const MODEL: &str = "gate_panel.gltf"; // fixed: a file no sample has
/// The bytes of [`MODEL`].
const PANEL: &[u8] = include_bytes!("../../tests/gate-b/panel.gltf");
/// The code of a script's runtime error.
const TRAP: &str = "ATL-SCR-0002"; // fixed: the registry of atlas-script
/// The seconds of the platform's way in the sample's script.
const SLOW: &str = "const double SECONDS = 4.0;"; // fixed: the line of the sample
/// The seconds the chain writes instead.
const FAST: &str = "const double SECONDS = 2.0;"; // fixed: twice the speed
/// Where the platform's tick begins.
const TICK: &str = "void tick(LocalTransform& transform, const CollisionLayers& layers) {\n"; // fixed: the line of the sample
/// The statement that moves the platform.
const MOVE: &str = "    transform.translation.z = FROM_Z + (TO_Z - FROM_Z) * along;\n"; // fixed: the line of the sample
/// The statement that fails.
const BROKEN: &str = "    along += 1 / zero;\n"; // fixed: a run refuses a whole division by zero
/// The edge of the texture in pixels.
const SIDE: u32 = 16; // fixed: one colour needs no more
/// The panel is seen when it covers more than one pixel in this many.
const SEEN: usize = 50; // fixed: well under what the panel covers, and the sample has nothing of its colours
/// How long the chain waits for the game before it calls it hung.
const HANG: Duration = Duration::from_mins(5); // fixed: a guard against a hang, never a speed claim
/// The input time of one frame of the Studio, and the pause after it.
const FRAME: Duration = Duration::from_millis(16); // fixed: a screen of 60 Hz
/// Lines of the console a failure tells.
const LAST: usize = 8; // fixed: enough to see why

/// What the console says of the platform's speed.
fn speed(metres: &str) -> String {
    format!("gate: the platform moves at {metres} m/s")
}

/// The sample's script with the lines that tell the platform's speed when it changes.
fn telling(script: &str) -> Result<String> {
    for line in [SLOW, TICK, MOVE] {
        if !script.contains(line) {
            return Err(stage_error(
                "reload",
                format!("{SCRIPT} has no line `{}`", line.trim()),
            ));
        }
    }
    let begin =
        format!("string told = \"\";\n\n{TICK}    double from = transform.translation.z;\n");
    let end = format!(
        "{MOVE}    double went = (transform.translation.z - from) / dt();
    if (went < 0.0) {{ went = -went; }}
    string line = \"gate: the platform moves at \" + formatFloat(went, \"\", 0, 2) + \" m/s\";
    if (line != told) {{ log_info(line); told = line; }}
"
    );
    Ok(script.replace(TICK, &begin).replace(MOVE, &end))
}

/// The sample's script with a runtime error, and the line it is at.
fn broken(script: &str) -> (String, usize) {
    let text = script.replace(TICK, &format!("{TICK}    int zero = 0;\n{BROKEN}"));
    let before = text.lines().take_while(|l| *l != BROKEN.trim_end()).count();
    (text, before + 1)
}

/// Whether `message` names `line` of the script.
pub(super) fn names(message: &str, line: usize) -> bool {
    [format!("{SCRIPT}:{line}"), format!("line {line}")]
        .iter()
        .any(|place| {
            message.match_indices(place.as_str()).any(|(at, found)| {
                let after = message.get(at + found.len()..).unwrap_or_default();
                !after.starts_with(|c: char| c.is_ascii_digit())
            })
        })
}

/// Whether the panel's colour (1 green, 0 red) covers its part of a picture.
pub(super) fn shows(pixels: &[u8], colour: usize) -> bool {
    let other = 1 - colour;
    let of_it = pixels
        .chunks_exact(4)
        .filter(|p| p[colour] > 60 && p[colour] / 3 > p[other] && p[colour] / 3 > p[2])
        .count();
    of_it * SEEN > pixels.len() / 4
}

fn write(ctx: &Ctx, stage: &str, path: &str, bytes: &[u8]) -> Result<()> {
    std::fs::write(ctx.dir.join(path), bytes)
        .map_err(|e| stage_error(stage, format!("cannot write {path}: {}", e.kind())))
}

fn picture(rgb: [u8; 3]) -> Result<Vec<u8>> {
    let pixels = [rgb[0], rgb[1], rgb[2], 255].repeat((SIDE * SIDE) as usize);
    atlas_image::encode_png(SIDE, SIDE, &pixels)
}

/// How often the console says a line with `words`.
fn told(studio: &Session<Studio>, words: &str) -> u32 {
    let lines = &studio.app().shared().diagnostics;
    let found = lines.iter().filter(|d| d.message.contains(words));
    found.map(|d| d.count).sum()
}

/// Frames of the Studio until `done`; an error with the console's last lines when the run ends
/// or nothing happens.
fn until(
    studio: &mut Session<Studio>,
    (stage, what): (&str, &str),
    mut done: impl FnMut(&Session<Studio>) -> bool,
) -> Result<()> {
    let start = Instant::now();
    loop {
        studio.frame(&[], FRAME);
        if done(studio) {
            return Ok(());
        }
        let shared = studio.app().shared();
        let play = shared.play.state();
        let ended = matches!(play, PlayState::Crashed | PlayState::Unavailable);
        if ended || start.elapsed() > HANG {
            let lines = shared.diagnostics.iter().rev().take(LAST);
            let last: Vec<String> = lines.map(|d| format!("{} {}", d.code, d.message)).collect();
            return Err(stage_error(
                stage,
                format!(
                    "never: {what} (the game is {play:?}); the console, newest first: {}",
                    last.join(" | ")
                ),
            ));
        }
        std::thread::sleep(FRAME);
    }
}

fn is(studio: &Session<Studio>, state: PlayState) -> bool {
    studio.app().shared().play.state() == state
}

/// Whether the Game panel shows the panel in `colour` and not in the other one.
fn seen(studio: &Session<Studio>, colour: usize) -> bool {
    let frame = studio.app().shared().play.game().frame();
    frame.is_some_and(|f| shows(&f.pixels, colour) && !shows(&f.pixels, 1 - colour))
}

fn open(ctx: &Ctx, stage: &str, mode: PlayMode) -> Result<Session<Studio>> {
    let mut studio = open_studio(ctx, stage)?;
    let launcher: Box<dyn Launcher> = match &ctx.runner {
        Some(exe) => Box::new(ProcessLauncher::new(exe.clone())),
        None => Box::new(InProcess),
    };
    let app = studio.app_mut();
    app.set_launcher(launcher);
    app.shared_mut().play.set_mode(mode);
    Ok(studio)
}

/// Places the panel in the edited scene, before the camera and beside the course.
fn place_panel(studio: &mut Session<Studio>) -> Result<()> {
    let position = Value::List([0.0, 1.0, -2.0].map(Value::Float).to_vec());
    let mesh = obj(&[
        ("path", text(MODEL)),
        ("texture", text(TEXTURE)),
        ("color", Value::List(Vec::new())),
    ]);
    let fields = obj(&[
        ("transform", obj(&[("position", position)])),
        ("Mesh", mesh),
    ]);
    let entity = obj(&[("name", text("Gate panel")), ("fields", fields)]);
    let shared = studio.app_mut().shared_mut();
    shared.run("scene.entity.create", entity).map(|_| ())
}

/// The script of the sample, with the line ends of every system read as one.
fn script(ctx: &Ctx, stage: &str) -> Result<String> {
    std::fs::read_to_string(ctx.dir.join(SCRIPT))
        .map(|text| text.replace("\r\n", "\n"))
        .map_err(|e| stage_error(stage, format!("{SCRIPT}: {}", e.kind())))
}

/// The Studio of the two stages.
#[derive(Default)]
pub(super) struct PlayStages {
    studio: Option<Session<Studio>>,
    memory: Option<String>,
}

impl PlayStages {
    /// The peak memory of the game's process, read at the end of the error stage.
    pub(super) fn memory(&self) -> &str {
        self.memory
            .as_deref()
            .unwrap_or("peak memory not measured: the game ran in this process")
    }

    /// Step 3 of the chain.
    pub(super) fn reload(&mut self, ctx: &Ctx, now: &mut dyn FnMut() -> Duration) -> Result<Done> {
        const STAGE: &str = "reload"; // fixed: its name in the chain
        if let Err(e) = atlas_rhi::Gpu::headless() {
            return Ok(Done::Without(format!("no graphics adapter ({e})")));
        }
        let telling = telling(&script(ctx, STAGE)?)?;
        write(ctx, STAGE, TEXTURE, &picture([0, 255, 0])?)?;
        write(ctx, STAGE, MODEL, PANEL)?;
        write(ctx, STAGE, SCRIPT, telling.as_bytes())?;
        let studio = self.studio.insert(open(ctx, STAGE, PlayMode::Game)?);
        place_panel(studio)?;
        studio.app_mut().play_control(PlayEvent::Play);
        until(studio, (STAGE, "the platform at 1 m/s"), |s| {
            is(s, PlayState::Running) && told(s, &speed("1.00")) > 0
        })?;
        until(studio, (STAGE, "the green panel in the picture"), |s| {
            seen(s, 1)
        })?;
        if told(studio, &speed("2.00")) > 0 {
            return Err(stage_error(STAGE, "the platform was at 2 m/s before"));
        }
        let start = now();
        write(ctx, STAGE, SCRIPT, telling.replace(SLOW, FAST).as_bytes())?;
        until(studio, (STAGE, "the changed script's 2 m/s"), |s| {
            told(s, &speed("2.00")) > 0
        })?;
        let script_ms = now().saturating_sub(start).as_millis();
        let start = now();
        write(ctx, STAGE, TEXTURE, &picture([255, 0, 0])?)?;
        until(studio, (STAGE, "the changed texture's red panel"), |s| {
            seen(s, 0)
        })?;
        let texture_ms = now().saturating_sub(start).as_millis();
        let starts = told(studio, "atlas run: started ");
        if starts != 1 || !is(studio, PlayState::Running) {
            return Err(stage_error(
                STAGE,
                format!("the game started {starts} times"),
            ));
        }
        Ok(Done::Passed(format!(
            "{SCRIPT} from 1.00 to 2.00 m/s in {script_ms} ms, a texture from green to red in the Game panel in {texture_ms} ms, one start"
        )))
    }

    /// Step 4 of the chain; the files of the sample are as they were after it.
    pub(super) fn error(&mut self, ctx: &Ctx) -> Result<String> {
        const STAGE: &str = "error"; // fixed: its name in the chain
        let original = super::b::sample().join(SCRIPT);
        let restore = |stage| {
            std::fs::copy(&original, ctx.dir.join(SCRIPT))
                .map_err(|e| stage_error(stage, format!("cannot restore {SCRIPT}: {e}")))
        };
        restore(STAGE)?;
        let clean = script(ctx, STAGE)?;
        let (bad, line) = broken(&clean);
        write(ctx, STAGE, SCRIPT, bad.as_bytes())?;
        let mut studio = if let Some(studio) = self.studio.take() {
            studio
        } else {
            // The reload stage had no adapter: the game runs with no picture.
            let mut studio = open(ctx, STAGE, PlayMode::Headless)?;
            studio.app_mut().play_control(PlayEvent::Play);
            studio
        };
        let studio = &mut studio;
        let mut message = String::new();
        until(studio, (STAGE, "the runtime error in the console"), |s| {
            let lines = &s.app().shared().diagnostics;
            let error = lines.iter().find(|d| d.code == TRAP);
            message = error.map(|d| d.message.clone()).unwrap_or_default();
            error.is_some()
        })?;
        if !message.contains(SCRIPT) || !names(&message, line) {
            return Err(stage_error(
                STAGE,
                format!("the console does not name {SCRIPT} and line {line}: {message}"),
            ));
        }
        let stop = |studio: &mut Session<Studio>| {
            studio.app_mut().play_control(PlayEvent::Stop);
            until(studio, (STAGE, "the game stopped"), |s| {
                is(s, PlayState::Stopped)
            })
        };
        stop(studio)?;
        write(ctx, STAGE, SCRIPT, telling(&clean)?.as_bytes())?;
        studio.app_mut().shared_mut().diagnostics.clear();
        studio.app_mut().play_control(PlayEvent::Play);
        until(studio, (STAGE, "the fixed script after the restart"), |s| {
            is(s, PlayState::Running) && told(s, &speed("1.00")) > 0
        })?;
        let lines = &studio.app().shared().diagnostics;
        if lines.iter().any(|d| d.code == TRAP) {
            return Err(stage_error(STAGE, "the error is there after the fix"));
        }
        self.memory = ctx.runner.as_deref().map(super::b_figures::peak_memory);
        stop(studio)?;
        restore(STAGE)?;
        for file in [TEXTURE, MODEL] {
            remove(&ctx.dir.join(file));
            remove(&ctx.dir.join(format!("{file}.meta")));
        }
        Ok(format!(
            "{TRAP} at {SCRIPT} line {line} in the console; stopped, fixed, restarted"
        ))
    }
}

/// Removes a file that may not be there; what stays is seen in the content of the project.
fn remove(file: &Path) {
    let _ = std::fs::remove_file(file);
}
