//! Fuzz-lite: the manifest reader on arbitrary and damaged text never panics, and what it
//! accepts is valid and writes back to the same manifest.

use atlas_core::fuzz::mutations;
use proptest::prelude::*;

use crate::Manifest;

const SAMPLE: &str = "//! atlas project 1
{
  name: \"arena\",
  engine_api: \"0.1..0.2\",
  trust: \"locked\",
  entry_scene: \"scenes/main.atl\",
  settings: \"settings.atl\",
}
";

fn check(text: &str) -> bool {
    match Manifest::parse("fuzz.atl", text) {
        Ok(manifest) => {
            manifest.validate().unwrap();
            let written = manifest.to_text().unwrap();
            assert_eq!(Manifest::parse("fuzz.atl", &written).unwrap(), manifest);
            true
        }
        Err(_) => false,
    }
}

#[test]
fn damaged_manifests_never_panic() {
    let mut read = 0_u32;
    for bytes in mutations(SAMPLE.as_bytes(), 20_000) {
        if check(&String::from_utf8_lossy(&bytes)) {
            read += 1;
        }
    }
    assert!(read > 50, "only {read} damaged copies still read");
}

proptest! {
    #[test]
    fn arbitrary_text_never_panics(text in "\\PC{0,300}") {
        check(&text);
    }

    #[test]
    fn arbitrary_header_and_body_never_panic(body in "[ -~\\n]{0,200}") {
        check(&format!("//! atlas project 1\n{body}"));
    }
}
