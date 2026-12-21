//! Every key of the settings catalogue is read by a run (RN-2, boot-and-profiles section 10):
//! a value no reader can take stops the run that reads it, with an error naming the key. The
//! keys no run could obey left the catalogue; a project that still sets one runs, with a coded
//! warning per key (`ATL-PROJECT-0047`).

use std::path::Path;

use crate::export::export_project_with;
use crate::export_tests::Rig;
use crate::feedback::{push, GhOutput, GhRunner};
use crate::run::run_project;
use crate::{execute, Outcome};

/// The keys a project's settings held before RN-2 that no run can obey.
const RETIRED: [&str; 11] = [
    "boot.clock",
    "boot.log_filter",
    "boot.max_ticks",
    "boot.profile",
    "collision.broadphase",
    "collision.grid_cell_size",
    "collision.history_capacity",
    "collision.margin_steps",
    "collision.max_margin",
    "collision.max_refits",
    "collision.pair_reuse",
];

/// A value no reader of any key takes: a list of lists is not a number, a switch, a text, a
/// list of texts or numbers, nor a table.
const UNREADABLE: &str = "[[1]]";

/// A `gh` that is never there; the settings are read before it would be asked.
struct NoGh;

impl GhRunner for NoGh {
    fn gh(&mut self, _: &[&str]) -> std::io::Result<GhOutput> {
        Err(std::io::ErrorKind::NotFound.into())
    }
}

/// A settings document with `value` at the place of `key` (`a.b.c` is `{ a: { b: { c: v } } }`).
fn settings(key: &str, value: &str) -> String {
    let parts: Vec<&str> = key.split('.').collect();
    let mut body = value.to_owned();
    for part in parts.iter().rev() {
        body = format!("{{ {part}: {body} }}");
    }
    format!("//! atlas settings 1\n{body}\n")
}

/// The run that reads `key`, by its section, on the project of `rig`: what it says when it
/// fails, or `None` when it ran.
fn run_reading(rig: &Rig, key: &str) -> Option<String> {
    let dir = rig.project();
    let said = match key.split('.').next().unwrap_or_default() {
        "feedback" => {
            let out = push(&dir, &mut NoGh);
            (out.code != 0).then(|| out.stderr.join("\n"))
        }
        "pack" => {
            let preset = rig.preset(&format!("out-{}", key.replace('.', "-")));
            export_project_with(&dir, &preset, &rig.engine())
                .err()
                .map(|e| e.to_string())
        }
        _ => run_project(&dir, 1).err().map(|e| e.to_string()),
    };
    said
}

fn write_settings(dir: &Path, text: &str) {
    std::fs::write(dir.join("settings.atl"), text).unwrap();
}

#[test]
fn every_documented_key_is_read_by_a_run() {
    let catalogue = atlas_project::settings_catalogue().unwrap();
    let mut keys = 0;
    for spec in catalogue.specs() {
        let key = spec.key();
        assert!(!RETIRED.contains(&key), "{key} is retired but documented");
        let rig = Rig::new();
        assert_eq!(
            run_reading(&rig, key),
            None,
            "{key}: the plain project runs"
        );
        write_settings(&rig.project(), &settings(key, UNREADABLE));
        let said = run_reading(&rig, key).unwrap_or_else(|| panic!("no run reads {key}"));
        // The reader names the key, or the item or field of it that holds the fault.
        let named = ["`", "[", "."].map(|end| format!("`{key}{end}"));
        assert!(named.iter().any(|n| said.contains(n)), "{key}: {said}");
        keys += 1;
    }
    assert!(keys > 30, "{keys}");
    let retired: Vec<&str> = atlas_project::RETIRED_SETTINGS
        .iter()
        .map(|(key, _)| *key)
        .collect();
    assert_eq!(retired, RETIRED);
}

fn result_line(out: &Outcome) -> String {
    assert_eq!(out.code, 0, "{:?} {:?}", out.stdout, out.stderr);
    out.stdout.last().unwrap().clone()
}

#[test]
fn a_retired_key_warns_and_the_project_runs() {
    let rig = Rig::new();
    let dir = rig.project();
    let path = dir.to_string_lossy().into_owned();
    let run = || execute(&["run", &path, "--frames", "5"].map(str::to_owned), &dir);
    let plain = result_line(&run());

    let body: Vec<String> = RETIRED
        .iter()
        .map(|key| {
            let value = settings(key, "1");
            value.lines().nth(1).unwrap().to_owned()
        })
        .collect();
    for (key, line) in RETIRED.iter().zip(&body) {
        write_settings(&dir, &format!("//! atlas settings 1\n{line}\n"));
        let out = run();
        assert_eq!(result_line(&out), plain, "{key}: the same result");
        let said: Vec<&String> = out
            .stdout
            .iter()
            .chain(&out.stderr)
            .filter(|l| l.contains("ATL-PROJECT-0047"))
            .collect();
        assert_eq!(said.len(), 1, "{key}: {out:?}");
        assert!(said[0].contains("warning"), "{}", said[0]);
        assert!(said[0].contains(&format!("`{key}`")), "{}", said[0]);
    }
}
