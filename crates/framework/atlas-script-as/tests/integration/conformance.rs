//! The language-conformance suite (SHC-1) on the Atlas script, and the suite's own rules: every
//! case has a source in each language, and the list of gaps is exact.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::sync::Arc;

use atlas_core::Result;
use atlas_ecs::{JobSystem, World};
use atlas_reflect::TypeRegistry;
use atlas_script::conformance::{
    run_cases, run_suite, Conformance, Gap, Refusal, Source, CASES, GAPS, SOURCES,
};
use atlas_script::{
    load_as, Bindings, Budgets, Carry, EntitySinks, Exports, Frame, Language, ScriptFailure,
    ScriptHost, ScriptState, StateError,
};
use atlas_script_as::{ScriptSystem, LANGUAGE};

/// The code of the Atlas script for each refusal.
fn code(refusal: Refusal) -> &'static str {
    match refusal {
        Refusal::Syntax => "ATL-LANG-0006",
        Refusal::ReadOnly => "ATL-SCR-0011",
        Refusal::Budget => "ATL-SCR-0001",
        Refusal::Division => "ATL-SCR-0002",
    }
}

const ATLAS_SCRIPT: Conformance = Conformance {
    language: &LANGUAGE,
    code,
};

/// The Atlas script behind the trait, but for a tick that runs nothing.
#[derive(Debug)]
struct Idle(ScriptSystem);

/// The language of [`Idle`]: its files are those of the Atlas script.
const IDLE: Language = Language {
    name: "Idle",
    load: load_as::<Idle>,
    ..LANGUAGE
};

impl ScriptHost for Idle {
    fn load(file: &str, text: &str, types: &Bindings, budgets: &Budgets) -> Result<Self> {
        <ScriptSystem as ScriptHost>::load(file, text, types, budgets).map(Self)
    }

    fn language(&self) -> &'static Language {
        &IDLE
    }

    fn file(&self) -> &str {
        self.0.file()
    }

    fn entries(&self) -> Vec<&'static str> {
        self.0.entries()
    }

    fn reads(&self) -> Vec<&str> {
        self.0.reads()
    }

    fn writes(&self) -> Vec<&str> {
        self.0.writes()
    }

    fn writes_only_its_entity(&self) -> bool {
        self.0.writes_only_its_entity()
    }

    fn behaviour(&self) -> Option<&Arc<Exports>> {
        self.0.behaviour()
    }

    fn run_tick(
        &mut self,
        _: &JobSystem,
        _: &mut World,
        _: &TypeRegistry,
        _: &Frame<'_>,
        _: EntitySinks<'_>,
    ) -> Vec<ScriptFailure> {
        Vec::new()
    }

    fn saved_state(&self) -> std::result::Result<ScriptState, StateError> {
        self.0.saved_state()
    }

    fn unsaved_places(&self) -> Vec<atlas_core::Diagnostic> {
        self.0.unsaved_places()
    }

    fn with_state(
        &self,
        saved: Option<&ScriptState>,
    ) -> Result<Option<(Box<dyn ScriptHost>, Carry)>> {
        self.0.with_state(saved)
    }

    fn take_over(&mut self, old: &dyn ScriptHost) -> Result<Carry> {
        self.0.take_over(old)
    }

    fn budgets(&self) -> Budgets {
        self.0.budgets()
    }

    fn memory_used(&self) -> u64 {
        self.0.memory_used()
    }
}

fn text(name: &str) -> &'static str {
    SOURCES.iter().find(|s| s.name == name).unwrap().text
}

#[test]
fn atlas_script_passes_the_conformance_suite() {
    let report = run_suite(&ATLAS_SCRIPT);
    assert!(report.failures.is_empty(), "{:#?}", report.failures);
    assert!(report.gaps.is_empty(), "{:?}", report.gaps);
    assert_eq!(report.passed.len(), CASES.len());
}

/// A host whose tick does nothing passes only the cases that never run a script: the suite has
/// no other way to a host than the trait.
#[test]
fn the_conformance_suite_runs_through_the_trait() {
    let idle = Conformance {
        language: &IDLE,
        code,
    };
    let report = run_cases(&idle, SOURCES, &[]);
    assert_eq!(
        report.passed,
        [
            "loads_and_declares_its_access",
            "a_syntax_error_names_its_file_and_line",
            "a_write_to_a_read_only_component_is_refused",
        ]
    );
    assert_eq!(report.failures.len(), CASES.len() - report.passed.len());
}

#[test]
fn a_loaded_script_says_what_it_is_through_the_trait() {
    let types = atlas_script::conformance::types().unwrap();
    let bindings = Bindings::from_registry(&types);
    let source = "int64 a = 1; double b = 2.0; void tick_paused(Place& p) { p.x = b; }";
    let budgets = Budgets {
        steps: Some(77),
        ..Budgets::default()
    };
    let script = (LANGUAGE.load)("scripts/a.as", source, &bindings, &budgets).unwrap();
    assert_eq!(script.language().name, "Atlas script");
    assert_eq!(script.language().extension, "as");
    assert_eq!(script.file(), "scripts/a.as");
    assert_eq!(script.entries(), ["tick_paused"]);
    assert_eq!(script.budgets().steps, Some(77));
    let default = atlas_vm::Limits::default();
    assert_eq!(script.budgets().memory, Some(default.memory));
    assert_eq!(script.budgets().depth, Some(default.depth));
    assert_eq!(script.memory_used(), 16, "two module variables");
    assert!(script.unsaved_places().is_empty());
}

#[test]
fn a_script_takes_no_state_of_another_language() {
    let bindings = Bindings::default();
    let load = |text| (LANGUAGE.load)("a.as", text, &bindings, &Budgets::default()).unwrap();
    let mut script = load("int n = 1; void tick() { n = 2; }");
    let state = script.saved_state().unwrap();
    assert!(script.with_state(Some(&state)).unwrap().is_some());
    let globals = ScriptState::Globals(atlas_script::StateGlobals::default());
    assert!(script.with_state(Some(&globals)).unwrap().is_none());
    // A script of another host has nothing to hand over.
    let other = Idle(ScriptSystem::load("a.as", "void tick() {}", &bindings).unwrap());
    let error = script.take_over(&other).unwrap_err().to_string();
    assert!(error.contains("a.as"), "{error}");
    assert_eq!(script.saved_state().unwrap(), state, "it keeps its own");
}

#[test]
fn the_thread_case_runs_on_the_workers() {
    let types = atlas_script::conformance::types().unwrap();
    let bindings = Bindings::from_registry(&types);
    let script = ScriptSystem::load("wave.as", text("wave.as"), &bindings).unwrap();
    assert!(script.writes_only_its_entity());
}

#[test]
fn a_case_without_a_twin_source_fails_the_suite() {
    // Either twin: a source missing in the other language fails this host too.
    for missing in ["drift.lua", "drift.as"] {
        let sources: Vec<Source> = SOURCES
            .iter()
            .copied()
            .filter(|s| s.name != missing)
            .collect();
        let report = run_cases(&ATLAS_SCRIPT, &sources, GAPS);
        assert!(!report.failures.is_empty(), "{missing}");
        for failure in &report.failures {
            assert!(failure.contains(missing), "{failure}");
        }
    }
}

#[test]
fn the_list_of_gaps_must_be_true() {
    let gap = |case, because| Gap {
        language: "as",
        case,
        limitation: "L-test-01",
        because,
    };
    // A host with one failure: it gives its budget another code than the one expected.
    let host = Conformance {
        code: |refusal| match refusal {
            Refusal::Budget => "ATL-SCR-0003",
            other => code(other),
        },
        ..ATLAS_SCRIPT
    };
    let failures = |gaps: &[Gap]| run_cases(&host, SOURCES, gaps).failures;
    // A failure that is not listed.
    let unlisted = failures(&[]);
    assert_eq!(unlisted.len(), 1, "{unlisted:?}");
    let budget = "the_step_budget_stops_a_loop";
    let why = unlisted[0]
        .strip_prefix(&format!("as: {budget}: "))
        .unwrap();
    // A listed case that passes, one that fails for another reason, one that does not exist.
    let own = gap(budget, Box::leak(why.to_owned().into_boxed_str()));
    assert!(failures(&[own]).is_empty(), "the gap as it is");
    for (wrong, says) in [
        (gap("moves_an_entity", "x"), "passes"),
        (gap("no_such_case", "x"), "no_such_case"),
    ] {
        let found = failures(&[own, wrong]);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains(says), "{found:?}");
    }
    let other = gap(budget, "another reason");
    assert_eq!(failures(&[other]).len(), 1);
}
