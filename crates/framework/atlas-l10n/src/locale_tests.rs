//! Tests of locale parsing and the fallback chain.

use atlas_core::AtlasError;
use proptest::prelude::*;

use crate::Locale;

fn code(error: &AtlasError) -> String {
    error.code().to_string()
}

fn locale(text: &str) -> Locale {
    Locale::parse(text).unwrap()
}

#[test]
fn locale_parses_language_and_region() {
    let en = locale("en");
    assert_eq!(en.language(), "en");
    assert_eq!(en.region(), None);
    assert_eq!(en.to_string(), "en");

    let mx = locale("es-MX");
    assert_eq!(mx.language(), "es");
    assert_eq!(mx.region(), Some("MX"));
    assert_eq!(mx.to_string(), "es-MX");

    assert_eq!(
        mx.fallback_chain(),
        vec![locale("es-MX"), locale("es"), locale("en")]
    );
    assert_eq!(en.fallback_chain(), vec![locale("en")]);
    assert_eq!(
        locale("en-GB").fallback_chain(),
        vec![locale("en-GB"), locale("en")]
    );
}

#[test]
fn locale_rejects_garbage_with_coded_error() {
    for bad in [
        "", "e", "english", "EN", "en_US", "en-", "en-mx", "en-USA", "en-US-x", " en", "1a",
        "en-MX\n",
    ] {
        let error = Locale::parse(bad).expect_err(bad);
        assert_eq!(code(&error), "ATL-L10N-0001", "{bad:?}");
    }
    for unsupported in ["fr", "de-DE", "ja"] {
        let error = Locale::parse(unsupported).expect_err(unsupported);
        assert_eq!(code(&error), "ATL-L10N-0002", "{unsupported:?}");
    }
}

proptest! {
    #[test]
    fn locale_parse_never_panics(text in "\\PC*") {
        let _ = Locale::parse(&text);
    }
}
