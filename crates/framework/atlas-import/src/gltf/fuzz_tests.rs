//! Fuzz-lite: damaged models are coded errors or valid products, never a panic.

use atlas_core::fuzz::mutations;

use super::testkit::{
    glb, triangle_bytes, triangle_glb, triangle_gltf, triangle_json, with_buffer, with_top, Files,
};
use super::{GltfImporter, GltfLimits, ModelAsset};
use crate::testutil::png;
use crate::{ImportSettings, Imported, Importer};

fn small_limits() -> GltfLimits {
    GltfLimits {
        file_bytes: 1 << 20,
        vertex_count: 1 << 12,
        index_count: 1 << 12,
        total_vertices: 1 << 14,
        ..GltfLimits::default()
    }
}

/// Imports and checks what comes out; true if it imported.
fn check(bytes: &[u8]) -> bool {
    let importer = GltfImporter::with_limits(small_limits());
    let mut files = Files::default()
        .with("tri.bin", &triangle_bytes())
        .with("tex/rock.png", &png(3, 3));
    match importer.import_with(&mut files, bytes, &ImportSettings::default()) {
        Ok(Imported::Model(model)) => {
            valid(&model);
            true
        }
        Ok(other) => panic!("not a model: {other:?}"),
        Err(error) => {
            let code = error.code().to_string();
            assert!(code.starts_with("ATL-IMPORT-"), "{error}");
            false
        }
    }
}

fn valid(model: &ModelAsset) {
    for mesh in &model.meshes {
        let count = mesh.positions.len();
        assert!(count > 0 && mesh.indices.len().is_multiple_of(3) && !mesh.indices.is_empty());
        assert!(mesh.indices.iter().all(|&i| (i as usize) < count));
        assert!(mesh.positions.iter().flatten().all(|v| v.is_finite()));
        for len in [
            mesh.normals.len(),
            mesh.uv0.len(),
            mesh.uv1.len(),
            mesh.colours.len(),
            mesh.tangents.len(),
        ] {
            assert!(len == 0 || len == count);
        }
        if let Some(label) = &mesh.material {
            assert!(model.materials.iter().any(|m| &m.label == label));
        }
    }
}

fn corpus() -> Vec<Vec<u8>> {
    let image = png(2, 2);
    let mut bytes = triangle_bytes();
    bytes.extend_from_slice(&image);
    let embedded = triangle_json(None)
        .replace(
            "\"byteLength\":6}]",
            &format!("\"byteLength\":6}},{{\"buffer\":0,\"byteOffset\":44,\"byteLength\":{}}}]", image.len()),
        )
        .replace(
            "\"baseColorFactor\":[0.5,0.25,0.125,1],",
            "\"baseColorFactor\":[0.5,0.25,0.125,1],\"baseColorTexture\":{\"index\":0},",
        )
        .replace("\"nodes\":[{\"name\":\"Tri\",\"mesh\":0}]", "\"nodes\":[{\"children\":[1],\"translation\":[1,2,3]},{\"mesh\":0,\"matrix\":[1,0,0,0,0,1,0,0,0,0,1,0,0,0,0,1]}]");
    let embedded = with_top(
        &embedded,
        "\"images\":[{\"bufferView\":2,\"mimeType\":\"image/png\"}],\"textures\":[{\"source\":0}]",
    );
    let embedded = with_buffer(&embedded, &bytes, bytes.len());
    vec![
        triangle_gltf().into_bytes(),
        triangle_glb(),
        embedded.clone().into_bytes(),
        glb(&embedded.replace("\"uri\":\"data", "\"x\":\"data"), &bytes),
        triangle_json(Some("tri.bin")).into_bytes(),
    ]
}

/// Edits at the level of JSON tokens: numbers replaced by awkward ones, structure removed.
fn token_damage(text: &str) -> Vec<Vec<u8>> {
    const AWKWARD: [&str; 8] = [
        "-1",
        "4294967296",
        "1e999",
        "0.5",
        "99999999999999999999",
        "null",
        "\"x\"",
        "9007199254740991",
    ];
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let is_number = |b: u8| b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'e' | b'E' | b'+');
        if is_number(bytes[at]) && (at == 0 || !bytes[at - 1].is_ascii_alphanumeric()) {
            let mut end = at;
            while end < bytes.len() && is_number(bytes[end]) {
                end += 1;
            }
            for replacement in AWKWARD {
                let mut copy = bytes[..at].to_vec();
                copy.extend_from_slice(replacement.as_bytes());
                copy.extend_from_slice(&bytes[end..]);
                out.push(copy);
            }
            at = end;
        } else {
            if matches!(bytes[at], b'[' | b']' | b'{' | b'}' | b',' | b':' | b'"') {
                let mut copy = bytes.to_vec();
                copy.remove(at);
                out.push(copy);
            }
            at += 1;
        }
    }
    out
}

#[test]
fn damaged_gltf_and_glb_never_panic() {
    let corpus = corpus();
    for valid in &corpus {
        assert!(check(valid), "a file of the corpus must import");
    }
    let (mut total, mut imported) = (0_u64, 0_u64);
    for valid in &corpus {
        for bytes in mutations(valid, 5_000) {
            total += 1;
            imported += u64::from(check(&bytes));
        }
        if let Ok(text) = std::str::from_utf8(valid) {
            for bytes in token_damage(text) {
                total += 1;
                imported += u64::from(check(&bytes));
            }
        }
    }
    assert!(total >= 20_000, "only {total} damaged inputs");
    assert!(imported > 100, "only {imported} damaged files still import");
}

#[test]
fn damaged_binary_chunks_never_panic() {
    let valid = triangle_glb();
    for cut in 0..valid.len() {
        check(&valid[..cut]);
    }
    for at in 0..valid.len() {
        for value in [0_u8, 0xff, 0x80] {
            let mut bytes = valid.clone();
            bytes[at] = value;
            check(&bytes);
        }
    }
}
