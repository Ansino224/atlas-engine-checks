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
        (
            "joint_sets",
            GltfLimits {
                joint_sets: 0,
                ..d()
            },
            Rig::standard().gltf(),
        ),
        (
            "output_bytes",
            GltfLimits {
                output_bytes: 0,
                ..d()
            },
            shared(59),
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

/// The triangle with a normal stream that has no buffer view; its positions have none either
/// without `position_view`.
fn viewless(position_view: bool) -> String {
    let json = triangle_json(None)
        .replace("\"POSITION\":0", "\"POSITION\":0,\"NORMAL\":2")
        .replace(
            "],\"bufferViews\"",
            ",{\"componentType\":5126,\"count\":3,\"type\":\"VEC3\"}],\"bufferViews\"",
        );
    let json = if position_view {
        json
    } else {
        json.replacen(
            "{\"bufferView\":0,\"componentType\"",
            "{\"componentType\"",
            1,
        )
    };
    with_buffer(&json, &triangle_bytes(), 44)
}

#[test]
fn a_gltf_accessor_without_a_view_counts_against_the_limit() {
    // The buffer has 44 bytes, so the model may ask for `output_bytes` + 64 x 44: positions and
    // normals of 36 bytes each and 12 of indices.
    let only_ratio = GltfLimits {
        output_bytes: 0,
        ..GltfLimits::default()
    };
    let import = |text: &str, limits| {
        let importer = super::GltfImporter::with_limits(limits);
        let mut files = super::testkit::Files::default();
        let settings = crate::ImportSettings::default();
        super::testkit::import_with(&importer, &mut files, text.as_bytes(), &settings)
    };
    let model = import(&viewless(true), only_ratio).unwrap();
    assert_eq!(model.meshes[0].normals, vec![[0.0; 3]; 3], "zeros are kept");
    // 17 skins over one table of 65 536 matrices that has no data, 4 MiB each time it is read.
    let file = viewless(true);
    let rows = file.replace(
        "\"count\":3,\"type\":\"VEC3\"}],",
        "\"count\":3,\"type\":\"VEC3\"},{\"componentType\":5126,\"count\":65536,\"type\":\"MAT4\"}],",
    );
    assert_ne!(rows, file);
    let skins = |count| {
        let one = "{\"joints\":[0],\"inverseBindMatrices\":3}";
        with_top(
            &rows,
            &format!("\"skins\":[{}]", vec![one; count].join(",")),
        )
    };
    assert!(skins(17).len() < 4096, "a file of a few KB");
    assert!(import(&skins(15), GltfLimits::default()).is_ok());
    let error = import(&skins(17), GltfLimits::default()).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-IMPORT-0008", "{error}");
    assert!(error.to_string().contains("output_bytes"), "{error}");
    // Positions with no data are no mesh, whatever their number.
    let (code, args) = code_with_limits(&viewless(false), GltfLimits::default());
    assert_eq!(code, "ATL-IMPORT-0007", "{args:?}");
}

/// The triangle as this many primitives over the same accessors.
fn shared(primitives: usize) -> String {
    let one = "{\"attributes\":{\"POSITION\":0},\"indices\":1,\"material\":0}";
    let json = triangle_json(None);
    assert!(json.contains(one));
    let json = json.replace(one, &vec![one; primitives].join(","));
    with_buffer(&json, &triangle_bytes(), 44)
}

#[test]
fn an_accessor_read_by_many_primitives_counts_each_time() {
    let limits = GltfLimits {
        output_bytes: 0,
        ..GltfLimits::default()
    };
    // 48 bytes a primitive against 64 x 44: 58 fit, 59 do not.
    let importer = super::GltfImporter::with_limits(limits);
    let settings = crate::ImportSettings::default();
    let mut files = super::testkit::Files::default();
    super::testkit::import_with(&importer, &mut files, shared(58).as_bytes(), &settings).unwrap();
    let (code, args) = code_with_limits(&shared(59), limits);
    assert_eq!(code, "ATL-IMPORT-0008");
    assert!(
        args.iter().any(|(_, value)| value == "output_bytes"),
        "{args:?}"
    );
}
