//! Property and fuzz-lite tests: untrusted bytes never panic the importer.

use atlas_core::fuzz::mutations;
use proptest::prelude::*;

use crate::testutil::png;
use crate::{ImportSettings, Imported, Importer, TextureAsset, TextureImporter};

fn check(bytes: &[u8]) -> bool {
    match TextureImporter.import(bytes, &ImportSettings::default()) {
        Ok(Imported::Texture(t)) => {
            assert_eq!(
                t.data.len() as u64,
                u64::from(t.width) * u64::from(t.height) * 4
            );
            let again = TextureAsset::new(t.width, t.height, t.colour_space, t.data.clone());
            assert_eq!(again.unwrap().content_hash, t.content_hash);
            true
        }
        Ok(other) => panic!("not a texture: {other:?}"),
        Err(error) => {
            assert!(
                error.code().to_string().starts_with("ATL-IMPORT-"),
                "{error}"
            );
            false
        }
    }
}

proptest! {
    #[test]
    fn arbitrary_bytes_never_panic_the_importer(bytes in proptest::collection::vec(any::<u8>(), 0..300)) {
        check(&bytes);
    }

    #[test]
    fn arbitrary_bytes_after_a_signature_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..300)) {
        let mut with = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
        with.extend(bytes);
        check(&with);
    }
}

#[test]
fn damaged_copies_of_a_valid_png_are_coded_errors_or_valid_textures() {
    let valid = png(9, 5);
    assert!(check(&valid));
    let mut imported = 0;
    for bytes in mutations(&valid, 10_000) {
        if check(&bytes) {
            imported += 1;
        }
    }
    assert!(imported > 10, "only {imported} damaged files still import");
}
