//! The language-conformance suite of `atlas_script::conformance` (SHC-1) on Lua, through the
//! script-host trait (SHC-2).

use atlas_script::conformance::{run_suite, types, Conformance, Refusal, CASES};
use atlas_script::{Bindings, Budgets, ScriptState};
use atlas_script_lua::{LuaLimits, LANGUAGE};

/// The code of Lua for each refusal.
fn code(refusal: Refusal) -> &'static str {
    match refusal {
        Refusal::Syntax => "ATL-LUA-0001",
        Refusal::ReadOnly => "ATL-LUA-0008",
        Refusal::Budget => "ATL-LUA-0005",
        Refusal::Division => "ATL-LUA-0007",
    }
}

#[test]
fn lua_passes_the_conformance_suite() {
    let report = run_suite(&Conformance {
        language: &LANGUAGE,
        code,
    });
    assert!(report.failures.is_empty(), "{:#?}", report.failures);
    assert_eq!(report.gaps, ["reload_keeps_a_field"]);
    assert_eq!(report.passed.len() + report.gaps.len(), CASES.len());
}

#[test]
fn a_loaded_script_says_what_it_is_through_the_trait() {
    let bindings = Bindings::from_registry(&types().unwrap());
    let source = "access = { reads = { \"Drift\" }, writes = { \"Place\" } }\nlocal seen = 0\nfunction tick(e) seen = seen + 1 end\n";
    let budgets = Budgets {
        steps: Some(77),
        ..Budgets::default()
    };
    let script = (LANGUAGE.load)("scripts/a.lua", source, &bindings, &budgets).unwrap();
    assert_eq!(script.language().name, "Lua");
    assert_eq!(script.language().extension, "lua");
    assert_eq!(script.file(), "scripts/a.lua");
    assert_eq!(script.entries(), ["tick"]);
    assert_eq!(
        (script.reads(), script.writes()),
        (vec!["Drift"], vec!["Place"])
    );
    assert!(!script.writes_only_its_entity(), "nothing checks it");
    let memory = u64::try_from(LuaLimits::default().memory).unwrap();
    assert_eq!(script.budgets().steps, Some(77));
    assert_eq!(script.budgets().memory, Some(memory));
    assert_eq!(script.budgets().depth, None, "Lua has its own");
    assert!((1..memory).contains(&script.memory_used()));
    let told = script.unsaved_places();
    assert_eq!(told.len(), 1, "{told:?}");
    assert_eq!(told[0].code.to_string(), "ATL-LUA-0011");
}

#[test]
fn a_script_takes_no_state_of_another_language() {
    let source = "access = {}\nn = 1\nfunction tick() n = 2 end\n";
    let load = || (LANGUAGE.load)("a.lua", source, &Bindings::default(), &Budgets::default());
    let script = load().unwrap();
    let state = script.saved_state().unwrap();
    assert!(script.with_state(Some(&state)).unwrap().is_some());
    let variables = ScriptState::Variables(Vec::new());
    assert!(script.with_state(Some(&variables)).unwrap().is_none());
    let carry = load().unwrap().take_over(&*script).unwrap();
    assert!(carry.afresh, "its variables start again (L-script-lua-11)");
}
