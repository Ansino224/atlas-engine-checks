//! Every limit of the importer has a coded error, one case each.

use super::testkit::{
    code_with_limits, triangle_bytes, triangle_gltf, triangle_json, with_buffer, with_top, Rig,
};
use super::GltfLimits;

fn chain() -> String {
    let json = triangle_json(None).replace(
        "\"nodes\":[{\"name\":\"Tri\",\"mesh\":0}]",
        "\"nodes\":[{\"children\":[1]},{\"children\":[2]},{\"mesh\":0}]",
    );
    with_buffer(&json, &triangle_bytes(), 44)
}

fn textured() -> String {
    let json = triangle_gltf();
    with_top(
        &json,
        "\"images\":[{\"uri\":\"a.png\"}],\"textures\":[{\"source\":0}]",
    )
}

fn two_buffers() -> String {
    let json = triangle_gltf();
    let at = json.rfind(']').unwrap();
    format!("{},{{\"byteLength\":4}}{}", &json[..at], &json[at..])
}

#[test]
#[expect(clippy::too_many_lines, reason = "a table with one case per limit")]
fn every_limit_has_a_coded_error() {
    let d = GltfLimits::default;
    let cases: Vec<(&str, GltfLimits, String)> = vec![
        (
            "file_bytes",
            GltfLimits {
                file_bytes: 100,
                ..d()
            },
            triangle_gltf(),
        ),
        (
            "json_depth",
            GltfLimits {
                json_depth: 2,
                ..d()
            },
            triangle_gltf(),
        ),
        (
            "json_values",
            GltfLimits {
                json_values: 10,
                ..d()
            },
            triangle_gltf(),
        ),
        (
            "buffer_count",
            GltfLimits {
                buffer_count: 1,
                ..d()
            },
            two_buffers(),
        ),
        (
            "buffer_bytes",
            GltfLimits {
                buffer_bytes: 40,
                ..d()
            },
            triangle_gltf(),
        ),
        (
            "accessor_count",
            GltfLimits {
                accessor_count: 1,
                ..d()
            },
            triangle_gltf(),
        ),
        (
            "vertex_count",
            GltfLimits {
                vertex_count: 2,
                ..d()
            },
            triangle_gltf(),
        ),
        (
            "index_count",
            GltfLimits {
                index_count: 2,
                ..d()
            },
            triangle_gltf(),
        ),
        (
            "total_vertices",
            GltfLimits {
                total_vertices: 2,
                ..d()
            },
            triangle_gltf(),
        ),
        (
            "node_count",
            GltfLimits {
                node_count: 2,
                ..d()
            },
            chain(),
        ),
        (
            "node_depth",
            GltfLimits {
                node_depth: 2,
                ..d()
            },
            chain(),
        ),
        (
            "texture_count",
            GltfLimits {
                texture_count: 0,
                ..d()
            },
            textured(),
        ),
        (
            "primitive_count",
            GltfLimits {
                primitive_count: 0,
                ..d()
            },
            triangle_gltf(),
        ),
        (
            "material_count",
            GltfLimits {
                material_count: 0,
                ..d()
            },
            triangle_gltf(),
        ),
        (
            "joint_count",
            GltfLimits {
                joint_count: 1,
                ..d()
            },
            Rig::standard().gltf(),
        ),
        (
            "key_count",
            GltfLimits {
                key_count: 2,
                ..d()
            },
            Rig::standard().gltf(),
        ),
    ];
    for (what, limits, text) in cases {
        let (code, args) = code_with_limits(&text, limits);
        assert_eq!(code, "ATL-IMPORT-0008", "{what}");
        assert!(
            args.iter()
                .any(|(key, value)| key == "what" && value == what),
            "{what}: {args:?}"
        );
    }
}

#[test]
fn a_limit_is_inclusive_and_the_default_limits_accept_the_triangle() {
    let exact = GltfLimits {
        file_bytes: triangle_gltf().len(),
        buffer_count: 1,
        buffer_bytes: 44,
        accessor_count: 2,
        vertex_count: 3,
        index_count: 3,
        total_vertices: 3,
        node_count: 1,
        node_depth: 1,
        primitive_count: 1,
        material_count: 1,
        ..GltfLimits::default()
    };
    let importer = super::GltfImporter::with_limits(exact);
    let mut files = super::testkit::Files::default();
    let settings = crate::ImportSettings::default();
    let result =
        super::testkit::import_with(&importer, &mut files, triangle_gltf().as_bytes(), &settings);
    assert!(result.is_ok(), "{result:?}");
}
