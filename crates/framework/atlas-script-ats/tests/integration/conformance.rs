//! The language-conformance suite (SHC-1) on `AtlasScript`: what every host does alike.

use atlas_script::conformance::{run_suite, Conformance, Refusal, CASES};
use atlas_script_ats::LANGUAGE;

/// The code of `AtlasScript` for each refusal.
fn code(refusal: Refusal) -> &'static str {
    match refusal {
        Refusal::Syntax => "ATL-ATS-0014",
        Refusal::ReadOnly => "ATL-ATS-0040",
        Refusal::Budget => "ATL-SCR-0001",
        Refusal::Division => "ATL-SCR-0002",
    }
}

#[test]
fn atlasscript_passes_the_conformance_suite() {
    let report = run_suite(&Conformance {
        language: &LANGUAGE,
        code,
    });
    assert!(report.failures.is_empty(), "{:#?}", report.failures);
    assert_eq!(report.passed.len() + report.gaps.len(), CASES.len());
}
