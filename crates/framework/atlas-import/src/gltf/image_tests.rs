//! Images of a model: a JPEG decodes like a PNG, and an image that cannot be decoded becomes a
//! missing texture with an `ATL-IMPORT-0015` note while the rest of the model imports (partial
//! import, design section 6).

#![expect(
    clippy::float_cmp,
    reason = "the expected values are exact by construction"
)]

use super::testkit::{b64, glb, import_with, model, triangle_bytes, triangle_json, Files};
use super::{GltfImporter, TextureSource};
use crate::ImportSettings;

const JPEG: &[u8] = include_bytes!("../../tests/data/red_8x8.jpg");

const TEXTURED: (&str, &str) = (
    "\"baseColorFactor\":[0.5,0.25,0.125,1],",
    "\"baseColorFactor\":[0.5,0.25,0.125,1],\"baseColorTexture\":{\"index\":0},",
);

/// The triangle `.glb` with `image` in its binary chunk as the base colour picture.
fn glb_with_image(image: &[u8], mime: &str) -> Vec<u8> {
    glb_with_textures(image, mime, "\"textures\":[{\"source\":0}]")
}

/// [`glb_with_image`] with `textures` (the JSON member, samplers included) as its textures.
fn glb_with_textures(image: &[u8], mime: &str, textures: &str) -> Vec<u8> {
    let mut bin = triangle_bytes();
    bin.extend_from_slice(image);
    let json = triangle_json(None)
        .replace(
            "\"byteLength\":6}]",
            &format!(
                "\"byteLength\":6}},{{\"buffer\":0,\"byteOffset\":44,\"byteLength\":{}}}]",
                image.len()
            ),
        )
        .replace(
            "\"buffers\":[{\"byteLength\":44}]",
            &format!("\"buffers\":[{{\"byteLength\":{}}}]", bin.len()),
        )
        .replace(TEXTURED.0, TEXTURED.1);
    let json = super::testkit::with_top(
        &json,
        &format!("\"images\":[{{\"name\":\"photo\",\"bufferView\":2,\"mimeType\":\"{mime}\"}}],{textures}"),
    );
    glb(&json, &bin)
}

#[test]
fn an_embedded_jpeg_image_is_decoded() {
    let model = model(&glb_with_image(JPEG, "image/jpeg"));
    assert!(model.notes.is_empty(), "{:?}", model.notes);
    let TextureSource::Embedded(texture) = &model.textures[0].source else {
        panic!("embedded: {:?}", model.textures[0].source);
    };
    assert_eq!((texture.width, texture.height), (8, 8));
    assert!(texture.data[0] >= 250 && texture.data[1] <= 5, "red");
    let reference = model.materials[0].base_colour_texture.as_ref().unwrap();
    assert_eq!(reference.texture, model.textures[0].label);
}

#[test]
fn undecodable_image_becomes_missing_texture_and_note_atl_import_0015() {
    for bad in [
        &b"not a picture at all"[..],
        &JPEG[..40],
        b"\x89PNG\r\n\x1a\nbroken",
    ] {
        let model = model(&glb_with_image(bad, "image/jpeg"));
        assert_eq!(model.meshes.len(), 1, "the rest of the model imports");
        assert!(model.textures.is_empty(), "no texture product");
        let material = &model.materials[0];
        assert_eq!(material.base_colour_texture, None, "a missing texture");
        assert_eq!(
            material.base_colour,
            [0.5, 0.25, 0.125, 1.0],
            "the factor stays"
        );
        assert_eq!(model.notes.len(), 1, "{:?}", model.notes);
        let note = &model.notes[0];
        assert_eq!(note.code.to_string(), "ATL-IMPORT-0015");
        assert!(note.message.contains("image 0"), "{}", note.message);
        assert!(
            note.message.contains("photo"),
            "names the image: {}",
            note.message
        );
    }
}

#[test]
fn an_external_image_that_cannot_be_decoded_is_a_note_and_a_missing_one_an_error() {
    let json = triangle_json(Some("tri.bin")).replace(TEXTURED.0, TEXTURED.1);
    let json = super::testkit::with_top(
        &json,
        "\"images\":[{\"uri\":\"tex/rock.jpg\"}],\"textures\":[{\"source\":0}]",
    );
    let mut files = Files::default()
        .with("tri.bin", &triangle_bytes())
        .with("tex/rock.jpg", b"GIF89a");
    let settings = ImportSettings::default();
    let model = import_with(
        &GltfImporter::default(),
        &mut files,
        json.as_bytes(),
        &settings,
    )
    .unwrap();
    assert!(model.textures.is_empty());
    assert_eq!(model.notes[0].code.to_string(), "ATL-IMPORT-0015");
    assert_eq!(
        model.dependencies,
        ["tex/rock.jpg", "tri.bin"],
        "still a dependency"
    );
    let mut files = Files::default().with("tri.bin", &triangle_bytes());
    let error = import_with(
        &GltfImporter::default(),
        &mut files,
        json.as_bytes(),
        &settings,
    )
    .unwrap_err();
    assert_eq!(
        error.code().to_string(),
        "ATL-IMPORT-0014",
        "a missing file is not partial"
    );
}

#[test]
fn the_same_jpeg_as_a_data_uri_gives_the_same_texture() {
    let json = triangle_json(None)
        .replace(TEXTURED.0, TEXTURED.1)
        .replace(
            "\"buffers\":[{\"byteLength\":44}]",
            &format!(
                "\"buffers\":[{{\"byteLength\":44,\"uri\":\"data:application/octet-stream;base64,{}\"}}]",
                b64(&triangle_bytes())
            ),
        );
    let json = super::testkit::with_top(
        &json,
        &format!(
            "\"images\":[{{\"name\":\"photo\",\"uri\":\"data:image/jpeg;base64,{}\"}}],\"textures\":[{{\"source\":0}}]",
            b64(JPEG)
        ),
    );
    let by_uri = model(json.as_bytes());
    let in_glb = model(&glb_with_image(JPEG, "image/jpeg"));
    assert_eq!(by_uri.textures, in_glb.textures);
}

#[test]
fn the_jpeg_importer_applies_max_side_and_refuses_other_bytes() {
    use crate::{Importer, JpegImporter};
    let small = ImportSettings {
        max_side: 7,
        ..ImportSettings::default()
    };
    let error = JpegImporter.import(JPEG, &small).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-IMPORT-0003");
    let fits = ImportSettings {
        max_side: 8,
        ..ImportSettings::default()
    };
    assert!(
        JpegImporter.import(JPEG, &fits).is_ok(),
        "the limit is inclusive"
    );
    let error = JpegImporter.import(&JPEG[..60], &fits).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-IMPORT-0016");
}

#[test]
fn the_jpeg_importer_is_found_for_its_extensions() {
    let set = crate::ImporterSet::standard();
    for name in ["photo.jpg", "a/b.JPEG"] {
        assert_eq!(set.find(name).unwrap().id(), "atlas.texture.jpeg");
    }
}

/// [`glb_with_image`] with the texture naming `sampler` (a JSON object) as its sampler.
fn glb_with_sampler(sampler: &str) -> Vec<u8> {
    glb_with_textures(
        JPEG,
        "image/jpeg",
        &format!("\"textures\":[{{\"source\":0,\"sampler\":0}}],\"samplers\":[{sampler}]"),
    )
}

#[test]
fn a_gltf_sampler_is_read_onto_its_texture() {
    use crate::{TextureFilter, TextureSampler, TextureWrap};
    let nearest_clamp = "{\"magFilter\":9728,\"minFilter\":9984,\"wrapS\":33071,\"wrapT\":33648}";
    let sampled = model(&glb_with_sampler(nearest_clamp));
    assert!(sampled.notes.is_empty(), "{:?}", sampled.notes);
    let texture = &sampled.textures[0];
    assert_eq!(
        texture.sampler,
        TextureSampler {
            mag: TextureFilter::Nearest,
            min: TextureFilter::Nearest,
            mip: TextureFilter::Nearest,
            wrap_u: TextureWrap::Clamp,
            wrap_v: TextureWrap::Mirror,
            anisotropy: 1,
        }
    );
    assert_eq!(texture.label, "texture/photo.sampler0");
    // A sampler that says nothing is the default one: the label and hash stay as before.
    let plain = model(&glb_with_image(JPEG, "image/jpeg")).content_hash;
    let empty = model(&glb_with_sampler("{}"));
    assert_eq!(empty.textures[0].sampler, TextureSampler::default());
    assert_eq!(empty.textures[0].label, "texture/photo");
    assert_eq!(empty.content_hash, plain);
    assert_ne!(sampled.content_hash, plain);
    // A number the specification does not define is a damaged model.
    assert_eq!(
        super::testkit::code(&glb_with_sampler("{\"wrapS\":7}")),
        "ATL-IMPORT-0007"
    );
}
