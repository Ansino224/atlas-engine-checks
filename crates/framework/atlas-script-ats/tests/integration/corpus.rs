//! The corpus of messages: for each code `NNNN.ats` is a wrong file, `NNNN.txt` what the engine
//! says about it, and `NNNN.fixed.ats` the file after the fixes, when the message offers one.

use std::path::PathBuf;

use atlas_script_ats::{check, errors::REGISTRY, format, parse, unbuilt};

use super::common::fixed;
use super::world::bindings;

fn corpus(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/corpus")
        .join(name)
}

#[test]
fn every_message_has_a_wrong_file_its_text_and_a_fix_that_works() {
    for info in REGISTRY {
        let number = format!("{:04}", info.code.number());
        let text = std::fs::read_to_string(corpus(&format!("{number}.ats"))).unwrap();
        let name = format!("{number}.ats");
        // From 0034 on, the file reads well and means nothing.
        let meaning = info.code.number() > 33;
        let of = |name: &str, text: &str| {
            if meaning {
                check(name, text, &bindings()).diagnostics
            } else {
                parse(name, text).diagnostics
            }
        };
        let mut found = of(&name, &text);
        if number == "0032" {
            let error = format(&name, &text).unwrap_err();
            assert_eq!(error.code().to_string(), info.code.to_string());
            continue;
        }
        if number == "0033" {
            found = unbuilt(&parse(&name, &text).tree);
        }
        let said: String = found.iter().map(|d| d.render(|_| Some(&text))).collect();
        if std::env::var_os("ATLAS_UPDATE_GOLDEN").is_some() {
            std::fs::write(corpus(&format!("{number}.txt")), &said).unwrap();
        }
        let expected = std::fs::read_to_string(corpus(&format!("{number}.txt"))).unwrap();
        assert_eq!(said, expected, "{number}");
        assert!(
            found.iter().all(|d| d.code == info.code),
            "{number}: {said}"
        );
        let mended = corpus(&format!("{number}.fixed.ats"));
        if found.iter().any(|d| !d.fixes.is_empty()) {
            let result = fixed(&text, &found);
            if std::env::var_os("ATLAS_UPDATE_GOLDEN").is_some() {
                std::fs::write(&mended, &result).unwrap();
            }
            assert_eq!(
                result,
                std::fs::read_to_string(&mended).unwrap(),
                "{number}"
            );
            let again = of(&name, &result);
            assert!(again.is_empty(), "{number}: {again:?}");
        } else {
            assert!(!mended.exists(), "{number} offers no fix");
        }
    }
}
