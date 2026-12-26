//! Tangents made at import: a model whose material has a normal map and whose meshes have
//! normals and texture coordinates but no tangents gets them; the generator itself on a quad,
//! a mirrored layout, degenerate coordinates and random triangles.

#![expect(
    clippy::float_cmp,
    reason = "the handedness is exactly 1 or -1 by construction"
)]

use proptest::prelude::*;

use super::testkit::{b64, model};
use super::{generate_tangents, ModelAsset};
use crate::testutil::png;

/// A unit quad in the plane z = 0 facing `+Z`, the picture upright on it (v grows downwards),
/// with a normal map when `normal_map`.
pub(super) fn quad(normal_map: bool) -> ModelAsset {
    let mut bytes = Vec::new();
    let floats = [
        // positions
        -1.0_f32, -1.0, 0.0, 1.0, -1.0, 0.0, 1.0, 1.0, 0.0, -1.0, 1.0, 0.0, // normals
        0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, // uv
        0.0, 1.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0,
    ];
    for f in floats {
        bytes.extend_from_slice(&f.to_le_bytes());
    }
    for i in [0_u16, 1, 2, 0, 2, 3] {
        bytes.extend_from_slice(&i.to_le_bytes());
    }
    let image = png(2, 2);
    let image_at = bytes.len();
    bytes.extend_from_slice(&image);
    let texture = if normal_map {
        "\"normalTexture\":{\"index\":0},"
    } else {
        ""
    };
    let json = format!(
        "{{\"asset\":{{\"version\":\"2.0\"}},\"scene\":0,\"scenes\":[{{\"nodes\":[0]}}],\
\"nodes\":[{{\"mesh\":0}}],\
\"meshes\":[{{\"name\":\"Quad\",\"primitives\":[{{\"attributes\":{{\"POSITION\":0,\"NORMAL\":1,\"TEXCOORD_0\":2}},\"indices\":3,\"material\":0}}]}}],\
\"materials\":[{{\"name\":\"Bumpy\",{texture}\"pbrMetallicRoughness\":{{}}}}],\
\"images\":[{{\"bufferView\":4,\"mimeType\":\"image/png\"}}],\"textures\":[{{\"source\":0}}],\
\"accessors\":[{{\"bufferView\":0,\"componentType\":5126,\"count\":4,\"type\":\"VEC3\"}},\
{{\"bufferView\":1,\"componentType\":5126,\"count\":4,\"type\":\"VEC3\"}},\
{{\"bufferView\":2,\"componentType\":5126,\"count\":4,\"type\":\"VEC2\"}},\
{{\"bufferView\":3,\"componentType\":5123,\"count\":6,\"type\":\"SCALAR\"}}],\
\"bufferViews\":[{{\"buffer\":0,\"byteOffset\":0,\"byteLength\":48}},{{\"buffer\":0,\"byteOffset\":48,\"byteLength\":48}},\
{{\"buffer\":0,\"byteOffset\":96,\"byteLength\":32}},{{\"buffer\":0,\"byteOffset\":128,\"byteLength\":12}},\
{{\"buffer\":0,\"byteOffset\":{image_at},\"byteLength\":{}}}],\
\"buffers\":[{{\"byteLength\":{},\"uri\":\"data:application/octet-stream;base64,{}\"}}]}}",
        image.len(),
        bytes.len(),
        b64(&bytes)
    );
    model(json.as_bytes())
}

fn close(a: [f32; 4], b: [f32; 4]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5)
}

#[test]
fn tangents_generated_when_missing() {
    let bumpy = quad(true);
    assert!(bumpy.materials[0].normal_texture.is_some());
    let mesh = &bumpy.meshes[0];
    assert_eq!(mesh.tangents.len(), 4, "tangents made for the normal map");
    for t in &mesh.tangents {
        assert!(close(*t, [1.0, 0.0, 0.0, 1.0]), "{t:?}");
    }
    // Without a normal map nothing needs them; the file's own tangents are never replaced.
    assert!(quad(false).meshes[0].tangents.is_empty());
    assert_ne!(
        bumpy.meshes[0].content_hash,
        quad(false).meshes[0].content_hash
    );
}

#[test]
fn the_generator_follows_the_picture_and_its_mirror() {
    let positions = [[-1.0, -1.0, 0.0], [1.0, -1.0, 0.0], [1.0, 1.0, 0.0]];
    let normals = [[0.0, 0.0, 1.0]; 3];
    let upright = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0]];
    let t = generate_tangents(&positions, &normals, &upright, &[0, 1, 2]);
    assert!(t.iter().all(|t| close(*t, [1.0, 0.0, 0.0, 1.0])), "{t:?}");
    // The picture mirrored left to right: u grows towards -X, the handedness flips.
    let mirrored = [[1.0, 1.0], [0.0, 1.0], [0.0, 0.0]];
    let t = generate_tangents(&positions, &normals, &mirrored, &[0, 1, 2]);
    assert!(t.iter().all(|t| close(*t, [-1.0, 0.0, 0.0, -1.0])), "{t:?}");
    // Every corner at the same coordinate: any unit tangent across the normal.
    let flat = [[0.5, 0.5]; 3];
    for t in generate_tangents(&positions, &normals, &flat, &[0, 1, 2]) {
        assert!((t[0] * t[0] + t[1] * t[1] + t[2] * t[2] - 1.0).abs() < 1e-5);
        assert!(t[2].abs() < 1e-5 && t[3].abs() == 1.0, "{t:?}");
    }
}

proptest! {
    #[test]
    fn generated_tangents_are_unit_and_across_the_normal(
        p in prop::array::uniform9(-10.0_f32..10.0),
        uv in prop::array::uniform6(-2.0_f32..2.0),
    ) {
        let positions = [[p[0], p[1], p[2]], [p[3], p[4], p[5]], [p[6], p[7], p[8]]];
        let normals = [[0.0, 1.0, 0.0], [0.6, 0.8, 0.0], [0.0, 0.8, 0.6]];
        let uvs = [[uv[0], uv[1]], [uv[2], uv[3]], [uv[4], uv[5]]];
        for (t, n) in generate_tangents(&positions, &normals, &uvs, &[0, 1, 2]).iter().zip(normals) {
            let length = (t[0] * t[0] + t[1] * t[1] + t[2] * t[2]).sqrt();
            prop_assert!((length - 1.0).abs() < 1e-4, "{:?}", t);
            prop_assert!((t[0] * n[0] + t[1] * n[1] + t[2] * n[2]).abs() < 1e-4, "{:?}", t);
            prop_assert!(t[3] == 1.0 || t[3] == -1.0);
        }
    }
}
