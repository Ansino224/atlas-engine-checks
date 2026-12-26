//! The words of a run's errors: every error of a run has them in both languages, with one thing to
//! do for an installed engine that names no tool of the people who build it.

use super::{say, told};
use crate::session::ThemeChoice;
use crate::strings::Lang;
use crate::studio_support::{Rig, SCENE};
use atlas_cli::errors::{RUN_EXIT, RUN_PROTOCOL, RUN_START, RUN_TIMEOUT};
use atlas_core::err;

#[test]
fn an_installed_engine_has_one_way_out() {
    let errors = [
        err!(RUN_START, reason = "x"),
        err!(RUN_EXIT, code = 3, last = "x"),
        err!(RUN_TIMEOUT, ms = 2000),
        err!(RUN_PROTOCOL, exe = "a/atlas", reason = "x"),
        err!(crate::errors::VIEW_FALLBACK, reason = "x"),
    ];
    let mut said = Vec::new();
    for lang in [Lang::En, Lang::Es] {
        let size = (1280, 720);
        let r = Rig::with("words-installed", SCENE, size, lang, ThemeChoice::Dark);
        let shared = r.studio().shared();
        for e in &errors {
            let line = told(e, shared, true);
            let fix = line.fix.unwrap();
            assert!(!line.message.contains('{'), "{}", line.message);
            assert!(!fix.contains("cargo") && !fix.contains("error."), "{fix}");
            assert!(!line.message.ends_with('.'), "{}", line.message);
            said.push((line.message, fix));
        }
    }
    let (en, es) = said.split_at(errors.len());
    for (en, es) in en.iter().zip(es) {
        assert_ne!(en.0, es.0);
        assert_ne!(en.1, es.1);
    }
    // In English the words are the registry's: what an agent and the terminal read.
    for (e, (message, _)) in errors.iter().zip(en) {
        assert_eq!(e.to_diagnostic().message, *message);
    }
}

#[test]
fn an_argument_is_said_by_its_key() {
    let r = Rig::new("words-say");
    let e = err!(RUN_PROTOCOL, exe = "a/atlas", reason = "raw");
    let e = say(&e, "reason", "run.reason.failed", &[("why", "no access")]);
    let line = told(&e, r.studio().shared(), false);
    let said = "it cannot start: no access";
    assert!(line.message.ends_with(said), "{}", line.message);
    assert!(line.fix.unwrap().contains("cargo studio"));
    // An error with no words of its own keeps the registry's.
    let other = atlas_core::AtlasError::NotFound("x".into());
    let line = told(&other, r.studio().shared(), true);
    assert_eq!(line, crate::panel::Diagnostic::of(&other, None));
}
