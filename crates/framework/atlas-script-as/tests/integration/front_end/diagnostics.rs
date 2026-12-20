use atlas_core::{apply_edits, Applicability, Kind, Severity};
use atlas_script_as::{errors, format, parse};

#[test]
fn diagnostics_use_the_structured_envelope_with_codes() {
    let text = "void main() {\n    int x = 1\n}\n";
    let parsed = parse("scripts/main.as", text);
    assert_eq!(parsed.diagnostics.len(), 1);
    let d = &parsed.diagnostics[0];
    assert_eq!(d.code.to_string(), "ATL-LANG-0005");
    assert_eq!(d.severity, Severity::Error);
    assert_eq!(d.kind, Kind::Content);
    assert_eq!(d.message, "Expected `;`, found `}`");
    // The span points just after the last token of the unfinished statement.
    let span = d.span.as_ref().unwrap();
    assert_eq!(span.file, "scripts/main.as");
    let after_one = text.find("= 1").unwrap() + 3;
    assert_eq!((span.start, span.end), (after_one, after_one));
    // One hint line from the registry, and a fix that inserts the missing token.
    assert_eq!(d.hints, vec![errors::EXPECTED.hint.to_owned()]);
    assert_eq!(d.fixes.len(), 1);
    assert_eq!(d.fixes[0].applicability, Applicability::Maybe);
    let edits: Vec<&atlas_core::Edit> = d.fixes[0].edits.iter().collect();
    let repaired = apply_edits(text, &edits).unwrap();
    assert_eq!(repaired, "void main() {\n    int x = 1;\n}\n");
    assert!(parse("scripts/main.as", &repaired).diagnostics.is_empty());
    // The machine form carries the code and the span.
    let json = d.to_json_line();
    assert!(json.contains("\"code\":\"ATL-LANG-0005\""), "{json}");
    assert!(json.contains("scripts/main.as"), "{json}");

    // `into_result` gives the first error as a coded error; the formatter refuses broken files.
    let error = parse("a.as", "int = ;").into_result().unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-LANG-0005");
    let error = format("a.as", "int = ; class").unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-LANG-0009");

    // Every code of the domain has a one-line hint and is a content or usage error.
    for info in errors::REGISTRY {
        assert_eq!(info.code.domain(), "LANG");
        assert!(
            !info.hint.is_empty() && !info.hint.contains('\n'),
            "{}",
            info.code
        );
        assert!(
            matches!(info.kind, Kind::Content | Kind::Usage),
            "{}",
            info.code
        );
    }
}
