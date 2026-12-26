//! The log settings of a project and of an export preset (`log.level`, `log.categories`,
//! `log.mute`; LOG-2).

use atlas_core::{ErrorCode, Route, Severity};

use crate::testutil::Scratch;
use crate::{export_presets_of, export_presets_text, log_settings, log_settings_of};
use crate::{LogSettings, Manifest, Preset};

fn of(body: &str) -> atlas_core::Result<LogSettings> {
    log_settings_of("settings.atl", &format!("//! atlas settings 1\n{body}\n"))
}

fn code(text: &str) -> ErrorCode {
    ErrorCode::parse(text).unwrap()
}

fn refused(body: &str, key: &str) {
    let error = of(body).unwrap_err();
    assert_eq!(
        error.code().to_string(),
        "ATL-PROJECT-0049",
        "{body}: {error}"
    );
    let shown = error.to_string();
    assert!(shown.contains(&format!("`{key}`")), "{body}: {shown}");
    assert!(shown.contains("`settings.atl`"), "{body}: {shown}");
}

#[test]
fn log_settings_read_level_categories_and_mute() {
    let log = of(concat!(
        "{ log: { level: \"debug\", categories: [\"phys=warning\", \" game.ai = trace\"],",
        " mute: [\"ATL-PROJECT-0036\", \"ATL-PHYS-0012\"] } }"
    ))
    .unwrap();
    assert_eq!(log.level, Some(Severity::Debug));
    assert_eq!(
        log.categories,
        Some(vec![
            ("game.ai".to_owned(), Severity::Trace),
            ("phys".to_owned(), Severity::Warning)
        ])
    );
    assert_eq!(
        log.mute,
        Some(vec![code("ATL-PROJECT-0036"), code("ATL-PHYS-0012")]),
        "the file's order"
    );
    let filter = log.filter();
    assert_eq!(filter.level(), Severity::Debug);
    assert_eq!(filter.level_for("game.ai.path"), Severity::Trace);
    assert_eq!(filter.level_for("phys"), Severity::Warning);
    assert_eq!(
        filter.mute(),
        [code("ATL-PHYS-0012"), code("ATL-PROJECT-0036")]
    );
    // No section, or an empty one: the default filter (info, nothing muted).
    assert_eq!(of("{}").unwrap(), LogSettings::default());
    assert_eq!(of("{ log: { } }").unwrap(), LogSettings::default());
    assert_eq!(
        LogSettings::default().filter(),
        atlas_core::LogFilter::default()
    );
}

#[test]
fn a_bad_level_is_refused_with_its_key() {
    refused("{ log: { level: \"loud\" } }", "log.level");
    refused("{ log: { level: 3 } }", "log.level");
    refused("{ log: { level: \"fatal\" } }", "log.level");
    refused(
        "{ log: { categories: [\"phys=loud\"] } }",
        "log.categories[0]",
    );
    refused(
        "{ log: { categories: [\"phys=info\", \"Phys=info\"] } }",
        "log.categories[1]",
    );
    refused("{ log: { categories: [\"phys\"] } }", "log.categories[0]");
    refused("{ log: { categories: [3] } }", "log.categories[0]");
    refused(
        "{ log: { categories: [\"phys=info\", \"phys=error\"] } }",
        "log.categories[1]",
    );
    refused(
        "{ log: { categories: { phys: \"info\" } } }",
        "log.categories",
    );
    refused("{ log: { mute: [\"PROJECT-36\"] } }", "log.mute[0]");
    refused("{ log: { mute: \"ATL-PROJECT-0036\" } }", "log.mute");
    refused("{ log: { colour: true } }", "log.colour");
    refused("{ log: 3 }", "log");
}

#[test]
fn log_level_off_is_refused() {
    refused("{ log: { level: \"off\" } }", "log.level");
    refused(
        "{ log: { categories: [\"render=off\"] } }",
        "log.categories[0]",
    );
    let shown = of("{ log: { level: \"off\" } }").unwrap_err().to_string();
    assert!(shown.contains("never"), "{shown}");
}

#[test]
fn an_unknown_muted_code_is_a_warning() {
    let log = of("{ log: { mute: [\"ATL-PROJECT-0036\", \"ATL-EXTRA-0001\"] } }").unwrap();
    let known = |c: ErrorCode| c.domain() == "PROJECT";
    let warnings = log.unknown_mutes("settings.atl", &known);
    assert_eq!(warnings.len(), 1);
    let warning = warnings[0].to_diagnostic();
    assert_eq!(warning.code.to_string(), "ATL-PROJECT-0050");
    assert_eq!(warning.severity, Severity::Warning);
    assert!(
        warning.message.contains("ATL-EXTRA-0001"),
        "{}",
        warning.message
    );
    assert!(
        warning.message.contains("`log.mute[1]`"),
        "{}",
        warning.message
    );
    // The unknown code still mutes: an extension may define it later.
    assert_eq!(log.filter().mute().len(), 2);
    assert!(LogSettings::default()
        .unknown_mutes("settings.atl", &known)
        .is_empty());
}

#[test]
fn an_export_preset_log_overrides_the_project() {
    let project = of("{ log: { level: \"info\", mute: [\"ATL-PROJECT-0036\"] } }").unwrap();
    let text = concat!(
        "//! atlas export 2\n",
        "{ presets: [ { name: \"Ship\", target: \"windows-x64\", log: { level: \"error\" } },",
        " { name: \"Plain\", target: \"windows-x64\" } ] }\n"
    );
    let presets = export_presets_of("export.atl", text).unwrap();
    assert_eq!(presets[0].log.level, Some(Severity::Error));
    assert_eq!(presets[0].log.mute, None);
    // A preset without a log writes none back (an empty one would be a new field).
    assert!(presets[1].log.is_empty() && !presets[0].log.is_empty());
    let plain = export_presets_text(&presets[1..]).unwrap();
    assert!(!plain.contains("log"), "{plain}");
    let filter = presets[0].log.over(&project).filter();
    let muted = Some(code("ATL-PROJECT-0036"));
    assert_eq!(filter.level(), Severity::Error);
    assert_eq!(
        filter.route(Severity::Warning, "project", muted),
        Route::Drop
    );
    assert_eq!(filter.route(Severity::Warning, "phys", None), Route::Drop);
    assert_eq!(filter.route(Severity::Error, "phys", None), Route::Keep);
    assert_eq!(
        filter.route(Severity::Error, "project", muted),
        Route::KeepHidden
    );
    // A preset without a log, and the default preset, use the project's.
    assert_eq!(presets[1].log, LogSettings::default());
    assert_eq!(presets[1].log.over(&project), project);
    assert_eq!(Preset::default().log.over(&project), project);
    // A preset's mute replaces the project's list.
    let other = of("{ log: { mute: [\"ATL-PHYS-0012\"] } }").unwrap();
    assert_eq!(other.over(&project).mute, Some(vec![code("ATL-PHYS-0012")]));
    // The canonical text keeps the preset's log and reads back the same.
    let again = export_presets_of("export.atl", &export_presets_text(&presets).unwrap()).unwrap();
    assert_eq!(again, presets);
    // A bad preset log names its key in the preset.
    let bad = text.replace("\"error\"", "\"off\"");
    let error = export_presets_of("export.atl", &bad)
        .unwrap_err()
        .to_string();
    assert!(error.contains("`presets[0].log.level`"), "{error}");
    // Version 1 has no log field.
    let v1 = text.replace("export 2", "export 1");
    assert!(export_presets_of("export.atl", &v1).is_err());
}

#[test]
fn log_settings_of_a_project_folder() {
    let scratch = Scratch::new();
    let manifest = Manifest::new("p").unwrap();
    assert_eq!(
        log_settings(scratch.path(), &manifest).unwrap(),
        LogSettings::default()
    );
    std::fs::write(
        scratch.path().join(&manifest.settings),
        "//! atlas settings 1\n{ log: { level: \"warning\" } }\n",
    )
    .unwrap();
    assert_eq!(
        log_settings(scratch.path(), &manifest).unwrap().level,
        Some(Severity::Warning)
    );
}

/// The bytes of the rig's settings file.
fn settings_bytes(rig: &crate::scene_rig::Rig) -> Option<Vec<u8>> {
    std::fs::read(rig.dir.path().join("settings.atl")).ok()
}

fn rig_with(body: &str) -> crate::scene_rig::Rig {
    let rig = crate::scene_rig::Rig::new();
    std::fs::write(
        rig.dir.path().join("settings.atl"),
        format!("//! atlas settings 1\n{body}\n"),
    )
    .unwrap();
    rig
}

fn read_back(rig: &crate::scene_rig::Rig) -> LogSettings {
    let text = String::from_utf8(settings_bytes(rig).unwrap()).unwrap();
    log_settings_of("settings.atl", &text).unwrap()
}

#[test]
fn log_keys_are_in_the_settings_catalogue() {
    use crate::scene_rig::{code as code_of, text};
    let catalogue = crate::settings_catalogue().unwrap();
    for key in ["log.level", "log.categories", "log.mute"] {
        let spec = catalogue.spec(key).unwrap_or_else(|| panic!("{key}"));
        assert_eq!(spec.apply_of(), atlas_config::Apply::Live, "{key}");
    }
    // `set log.level debug` writes the project's file; its undo gives the bytes back.
    let mut rig = rig_with("{ log: { mute: [\"ATL-PHYS-0012\"] } }");
    let before = settings_bytes(&rig);
    let done = rig
        .run(
            "settings.set",
            &[("key", text("log.level")), ("value", text("debug"))],
        )
        .unwrap();
    let now = read_back(&rig);
    assert_eq!(now.level, Some(Severity::Debug));
    assert_eq!(now.mute, Some(vec![code("ATL-PHYS-0012")]));
    let ana = rig.ana.clone();
    rig.undo(&ana, &done.undo.clone().unwrap()).unwrap();
    assert_eq!(settings_bytes(&rig), before);
    // A list key is checked by the section's reader and refused with its key.
    let refused = rig.run(
        "settings.set",
        &[
            ("key", text("log.categories")),
            ("value", atlas_reflect::Value::List(vec![text("Phys=info")])),
        ],
    );
    assert_eq!(code_of(&refused), "ATL-PROJECT-0049");
    let refused = rig.run(
        "settings.set",
        &[("key", text("log.level")), ("value", text("off"))],
    );
    assert!(refused.is_err());
    assert_eq!(settings_bytes(&rig), before, "nothing written");
}

#[test]
fn mute_in_project_is_one_undo_step() {
    use crate::scene_rig::{code as code_of, text};
    let mut rig = rig_with("{ log: { level: \"warning\", mute: [\"ATL-PHYS-0012\"] } }");
    let before = settings_bytes(&rig);
    let mute =
        |rig: &mut crate::scene_rig::Rig, c: &str| rig.run("settings.mute", &[("code", text(c))]);
    let done = mute(&mut rig, "ATL-PROJECT-0036").unwrap();
    let now = read_back(&rig);
    assert_eq!(
        now.mute,
        Some(vec![code("ATL-PHYS-0012"), code("ATL-PROJECT-0036")])
    );
    assert_eq!(now.level, Some(Severity::Warning), "the rest is kept");
    // One undo step takes it out and gives the bytes back.
    let ana = rig.ana.clone();
    rig.undo(&ana, &done.undo.clone().unwrap()).unwrap();
    assert_eq!(settings_bytes(&rig), before);
    // A code muted already changes nothing.
    mute(&mut rig, "ATL-PHYS-0012").unwrap();
    assert_eq!(settings_bytes(&rig), before);
    // A text that is no code is refused and writes nothing.
    assert_eq!(code_of(&mute(&mut rig, "PROJECT-36")), "ATL-PROJECT-0049");
    assert_eq!(settings_bytes(&rig), before);
    // A project without a settings file gets one with the code.
    let mut bare = crate::scene_rig::Rig::new();
    mute(&mut bare, "ATL-PROJECT-0036").unwrap();
    assert_eq!(read_back(&bare).mute, Some(vec![code("ATL-PROJECT-0036")]));
}
