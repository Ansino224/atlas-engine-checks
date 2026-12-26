//! Tests of the glTF importer: what a model becomes and what is refused.

use std::f64::consts::FRAC_1_SQRT_2;

use atlas_reflect::Value;

use super::testkit::{
    code, glb, import, import_with, model, triangle_bytes, triangle_glb, triangle_gltf,
    triangle_json, with_buffer, with_top, Files,
};
use super::{AlphaMode, GltfImporter, ModelAsset, TextureSource};
use crate::testutil::{pixels, png};
use crate::{ColourSpace, ImportSettings, TextureAsset};

fn entities(model: &ModelAsset) -> Vec<&Value> {
    match model.scene.value.field("entities") {
        Some(Value::List(items)) => items.iter().collect(),
        _ => Vec::new(),
    }
}

fn floats(value: Option<&Value>) -> Vec<f64> {
    match value {
        Some(Value::List(items)) => items
            .iter()
            .map(|item| match item {
                Value::Float(number) => *number,
                other => panic!("not a float: {other:?}"),
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn transform(entity: &Value, part: &str) -> Vec<f64> {
    floats(entity.field("transform").and_then(|t| t.field(part)))
}

fn text(value: Option<&Value>) -> &str {
    match value {
        Some(Value::Str(text)) => text,
        other => panic!("not a text: {other:?}"),
    }
}

fn close(left: &[f64], right: &[f64]) -> bool {
    left.len() == right.len() && left.iter().zip(right).all(|(a, b)| (a - b).abs() < 1e-9)
}

#[test]
fn a_minimal_triangle_gltf_with_a_base64_buffer_imports_one_mesh_and_one_material() {
    let model = model(triangle_gltf().as_bytes());
    assert_eq!(model.meshes.len(), 1);
    let mesh = &model.meshes[0];
    assert_eq!(mesh.label, "mesh/Tri");
    assert_eq!(
        mesh.positions,
        vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]
    );
    assert_eq!(mesh.indices, vec![0, 1, 2]);
    assert!(mesh.normals.is_empty() && mesh.tangents.is_empty() && mesh.uv0.is_empty());
    assert_eq!(mesh.material.as_deref(), Some("material/Paint"));
    assert_eq!(model.materials.len(), 1);
    let material = &model.materials[0];
    assert_eq!(material.label, "material/Paint");
    let expected = [0.5, 0.25, 0.125, 1.0];
    assert!(material
        .base_colour
        .iter()
        .zip(expected)
        .all(|(a, b)| (a - b).abs() < 1e-6));
    assert!((material.metallic - 0.3).abs() < 1e-6 && (material.roughness - 0.7).abs() < 1e-6);
    assert_eq!(material.alpha_mode, AlphaMode::Mask);
    assert!((material.alpha_cutoff - 0.4).abs() < 1e-6);
    assert!(material.double_sided);
    assert!(model.textures.is_empty() && model.dependencies.is_empty());
    assert!(model.notes.is_empty(), "{:?}", model.notes);
    let nodes = entities(&model);
    assert_eq!(nodes.len(), 1);
    assert_eq!(text(nodes[0].field("name")), "Tri");
    let Some(Value::List(parts)) = nodes[0].field("meshes") else {
        panic!("the entity has no meshes");
    };
    assert_eq!(text(parts[0].field("mesh")), "mesh/Tri");
    assert_eq!(text(parts[0].field("material")), "material/Paint");
    assert_eq!(model.scene.header.doc_type, "scene");
}

#[test]
fn the_same_triangle_as_a_glb_gives_identical_products() {
    let from_text = model(triangle_gltf().as_bytes());
    let from_glb = model(&triangle_glb());
    assert_eq!(from_text, from_glb);
    assert_eq!(from_text.content_hash, from_glb.content_hash);
}

fn textured_json() -> String {
    let json = triangle_json(Some("tri.bin")).replace(
        "\"baseColorFactor\":[0.5,0.25,0.125,1],",
        "\"baseColorFactor\":[0.5,0.25,0.125,1],\"baseColorTexture\":{\"index\":0},",
    );
    with_top(
        &json,
        "\"images\":[{\"uri\":\"tex/rock.png\"}],\"textures\":[{\"source\":0}]",
    )
}

#[test]
fn an_external_buffer_and_an_external_png_become_dependencies_of_the_import() {
    let mut files = Files::default()
        .with("tri.bin", &triangle_bytes())
        .with("tex/rock.png", &png(4, 4));
    let model = import_with(
        &GltfImporter::default(),
        &mut files,
        textured_json().as_bytes(),
        &ImportSettings::default(),
    )
    .unwrap();
    assert_eq!(model.dependencies, ["tex/rock.png", "tri.bin"]);
    files.reads.sort();
    assert_eq!(files.reads, ["tex/rock.png", "tri.bin"]);
    assert_eq!(model.textures.len(), 1);
    let expected = TextureAsset::new(4, 4, ColourSpace::Srgb, pixels(4, 4)).unwrap();
    assert_eq!(
        model.textures[0].source,
        TextureSource::File {
            path: "tex/rock.png".to_owned(),
            content_hash: expected.content_hash,
        }
    );
    assert_eq!(model.textures[0].colour_space, ColourSpace::Srgb);
    let reference = model.materials[0].base_colour_texture.as_ref().unwrap();
    assert_eq!(reference.texture, model.textures[0].label);
    assert_eq!(reference.tex_coord, 0);
}

#[test]
fn the_texture_that_a_file_names_is_part_of_the_model_hash() {
    let import_with_png = |bytes: &[u8]| {
        let mut files = Files::default()
            .with("tri.bin", &triangle_bytes())
            .with("tex/rock.png", bytes);
        import_with(
            &GltfImporter::default(),
            &mut files,
            textured_json().as_bytes(),
            &ImportSettings::default(),
        )
        .unwrap()
        .content_hash
    };
    assert_ne!(import_with_png(&png(4, 4)), import_with_png(&png(4, 5)));
}

#[test]
fn references_that_leave_the_project_or_are_missing_are_coded_errors() {
    let by_uri = |uri: &str| {
        let json = triangle_json(Some(uri));
        let mut files = Files::default().with("tri.bin", &triangle_bytes());
        import_with(
            &GltfImporter::default(),
            &mut files,
            json.as_bytes(),
            &ImportSettings::default(),
        )
        .unwrap_err()
        .code()
        .to_string()
    };
    assert_eq!(by_uri("http://example.org/tri.bin"), "ATL-IMPORT-0013");
    assert_eq!(by_uri("file:///tri.bin"), "ATL-IMPORT-0013");
    assert_eq!(by_uri("/tri.bin"), "ATL-IMPORT-0013");
    assert_eq!(by_uri("C:/tri.bin"), "ATL-IMPORT-0013");
    assert_eq!(by_uri("../tri.bin"), "ATL-IMPORT-0013");
    assert_eq!(by_uri("a/../../tri.bin"), "ATL-IMPORT-0013");
    assert_eq!(by_uri("sub%2F..%2F..%2Ftri.bin"), "ATL-IMPORT-0013");
    assert_eq!(by_uri("gone.bin"), "ATL-IMPORT-0014");
    let mut files = Files::default().with("tri.bin", &triangle_bytes());
    let json = triangle_json(Some("./sub/../tri.bin"));
    let again = import_with(
        &GltfImporter::default(),
        &mut files,
        json.as_bytes(),
        &ImportSettings::default(),
    );
    assert_eq!(
        again.unwrap_err().code().to_string(),
        "ATL-IMPORT-0013",
        "dot-dot is refused even inside"
    );
    let json = triangle_json(Some("./tri.bin"));
    let ok = import_with(
        &GltfImporter::default(),
        &mut files,
        json.as_bytes(),
        &ImportSettings::default(),
    )
    .unwrap();
    assert_eq!(ok.dependencies, ["tri.bin"]);
}

#[test]
fn an_embedded_png_image_in_a_buffer_view_is_decoded() {
    let image = png(2, 2);
    let mut bytes = triangle_bytes();
    bytes.extend_from_slice(&image);
    let json = triangle_json(None)
        .replace(
            "\"byteLength\":6}]",
            &format!(
                "\"byteLength\":6}},{{\"buffer\":0,\"byteOffset\":44,\"byteLength\":{}}}]",
                image.len()
            ),
        )
        .replace(
            "\"baseColorFactor\":[0.5,0.25,0.125,1],",
            "\"baseColorFactor\":[0.5,0.25,0.125,1],\"baseColorTexture\":{\"index\":0},",
        );
    let json = with_top(
        &json,
        "\"images\":[{\"bufferView\":2,\"mimeType\":\"image/png\"}],\"textures\":[{\"source\":0}]",
    );
    let json = with_buffer(&json, &bytes, bytes.len());
    let model = model(json.as_bytes());
    let expected = TextureAsset::new(2, 2, ColourSpace::Srgb, pixels(2, 2)).unwrap();
    assert_eq!(model.textures[0].source, TextureSource::Embedded(expected));
    assert!(model.dependencies.is_empty());
}

fn nodes_json() -> String {
    triangle_json(None).replace(
        "\"nodes\":[{\"name\":\"Tri\",\"mesh\":0}]",
        "\"nodes\":[{\"name\":\"Root\",\"translation\":[1,2,3],\"children\":[1,2]},\
{\"name\":\"Child\",\"mesh\":0,\"scale\":[2,2,2],\"rotation\":[0,0,0.7071067811865476,0.7071067811865476]},\
{\"name\":\"Matrix\",\"matrix\":[2,0,0,0,0,2,0,0,0,0,2,0,4,5,6,1]}]",
    )
}

fn nodes_model(settings: &ImportSettings) -> ModelAsset {
    let bytes = glb(&nodes_json(), &triangle_bytes());
    import_with(
        &GltfImporter::default(),
        &mut Files::default(),
        &bytes,
        settings,
    )
    .unwrap()
}

#[test]
fn node_hierarchy_and_trs_and_matrix_transforms_are_kept_and_the_unit_factor_applies() {
    let model = nodes_model(&ImportSettings::default());
    let nodes = entities(&model);
    assert_eq!(nodes.len(), 3);
    assert!(close(&transform(nodes[0], "position"), &[1.0, 2.0, 3.0]));
    assert!(close(&transform(nodes[1], "scale"), &[2.0, 2.0, 2.0]));
    assert!(close(
        &transform(nodes[1], "rotation"),
        &[0.0, 0.0, FRAC_1_SQRT_2, FRAC_1_SQRT_2]
    ));
    assert!(close(&transform(nodes[2], "position"), &[4.0, 5.0, 6.0]));
    assert!(close(&transform(nodes[2], "scale"), &[2.0, 2.0, 2.0]));
    assert!(
        transform(nodes[2], "rotation").is_empty(),
        "identity is left out"
    );
    let Some(Value::List(relations)) = model.scene.value.field("relations") else {
        panic!("no relations");
    };
    assert_eq!(relations.len(), 2);
    let root = text(nodes[0].field("id"));
    for (relation, child) in relations.iter().zip([nodes[1], nodes[2]]) {
        assert_eq!(text(relation.field("kind")), "parent");
        assert_eq!(text(relation.field("from")), text(child.field("id")));
        assert_eq!(text(relation.field("to")), root);
    }

    let doubled = nodes_model(&ImportSettings {
        unit_scale: 2.0,
        ..ImportSettings::default()
    });
    let nodes = entities(&doubled);
    assert!(close(&transform(nodes[0], "position"), &[2.0, 4.0, 6.0]));
    assert!(close(&transform(nodes[2], "position"), &[8.0, 10.0, 12.0]));
    assert!(
        close(&transform(nodes[1], "scale"), &[2.0, 2.0, 2.0]),
        "scale is not a length"
    );
    assert_eq!(
        doubled.meshes[0].positions,
        vec![[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 2.0, 0.0]]
    );
    assert_ne!(doubled.content_hash, model.content_hash);
}

#[test]
fn the_unit_factor_must_be_a_positive_finite_number() {
    for factor in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        let settings = ImportSettings {
            unit_scale: factor,
            ..ImportSettings::default()
        };
        assert!(settings.to_text().is_err(), "{factor}");
    }
    let text = "//! atlas import 1\n{ unit_scale: 0.01 }\n";
    let parsed = ImportSettings::parse("a.gltf.atl", text).unwrap();
    assert!((parsed.unit_scale - 0.01).abs() < 1e-12);
    assert_eq!(
        ImportSettings::parse("a.gltf.atl", &parsed.to_text().unwrap()).unwrap(),
        parsed
    );
    assert!(!ImportSettings::default()
        .to_text()
        .unwrap()
        .contains("unit_scale"));
}

fn required(extension: &str) -> Vec<u8> {
    with_top(
        &triangle_gltf(),
        &format!("\"extensionsRequired\":[\"{extension}\"],\"extensionsUsed\":[\"{extension}\"]"),
    )
    .into_bytes()
}

#[test]
fn a_required_extension_that_is_not_supported_is_refused_naming_it() {
    let error = import(&required("KHR_materials_clearcoat")).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-IMPORT-0011");
    assert!(
        error.to_string().contains("KHR_materials_clearcoat"),
        "{error}"
    );
    assert!(import(&required("KHR_texture_transform")).is_ok());
    assert!(import(&required("KHR_materials_emissive_strength")).is_ok());
    let used_only = with_top(&triangle_gltf(), "\"extensionsUsed\":[\"VENDOR_thing\"]");
    let model = model(used_only.as_bytes());
    assert!(model
        .notes
        .iter()
        .any(|note| note.message.contains("VENDOR_thing")));
    assert_eq!(model.notes[0].code.to_string(), "ATL-IMPORT-0015");
}

#[test]
fn draco_and_meshopt_are_refused_with_the_fix() {
    for extension in ["KHR_draco_mesh_compression", "EXT_meshopt_compression"] {
        let error = import(&required(extension)).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-IMPORT-0012", "{extension}");
        assert!(error.to_string().contains(extension));
        assert!(error
            .to_diagnostic()
            .hints
            .iter()
            .any(|hint| hint.contains("without mesh compression")));
    }
}

#[test]
fn unbound_skins_empty_animations_morph_targets_and_cameras_are_notes_that_name_them() {
    // Skins and animations are imported since AN-1; what is left out is named.
    let json = triangle_gltf()
        .replace("\"mesh\":0}]", "\"mesh\":0,\"camera\":0}]")
        .replace(
            "\"attributes\":{\"POSITION\":0}",
            "\"attributes\":{\"POSITION\":0,\"JOINTS_0\":0},\"targets\":[{\"POSITION\":0}]",
        )
        .replace(
            "\"componentType\":5126,\"count\":3,\"type\":\"VEC3\"",
            "\"componentType\":5126,\"count\":3,\"type\":\"VEC3\",\"sparse\":{\"count\":1}",
        );
    let json = with_top(
        &json,
        "\"animations\":[{\"channels\":[],\"samplers\":[]}],\"cameras\":[{\"type\":\"perspective\"}]",
    );
    let plain = model(triangle_gltf().as_bytes());
    let model = model(json.as_bytes());
    assert_eq!(model.meshes, plain.meshes, "the geometry is the same");
    let notes: String = model
        .notes
        .iter()
        .map(|note| note.message.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(model.skeletons.is_empty() && model.clips.is_empty());
    for named in [
        "clip/0",
        "skin attributes of mesh/Tri",
        "cameras",
        "morph targets",
        "sparse accessors",
    ] {
        assert!(notes.contains(named), "{named} not named in {notes}");
    }
    assert!(model
        .notes
        .iter()
        .all(|note| note.code.to_string() == "ATL-IMPORT-0015"));
}

fn bounds_case(name: &str, text: String, expected: &str) {
    assert_eq!(code(&text.into_bytes()), expected, "{name}");
}

fn view_edit(from: &str, to: &str) -> String {
    let json = triangle_json(None);
    assert!(json.contains(from), "{from}");
    with_buffer(&json.replace(from, to), &triangle_bytes(), 44)
}

#[test]
fn an_accessor_out_of_bounds_a_short_buffer_a_bad_stride_and_an_index_past_the_vertex_count_are_coded_errors(
) {
    let bounds = "ATL-IMPORT-0009";
    let damaged = "ATL-IMPORT-0007";
    bounds_case(
        "the accessor has more elements than its view holds",
        view_edit(
            "\"count\":3,\"type\":\"VEC3\"",
            "\"count\":4,\"type\":\"VEC3\"",
        ),
        bounds,
    );
    bounds_case(
        "the view ends past its buffer",
        view_edit(
            "\"byteOffset\":36,\"byteLength\":6",
            "\"byteOffset\":36,\"byteLength\":60",
        ),
        bounds,
    );
    bounds_case(
        "the accessor offset pushes it past its view",
        view_edit(
            "\"componentType\":5123,\"count\":3",
            "\"byteOffset\":4,\"componentType\":5123,\"count\":3",
        ),
        bounds,
    );
    bounds_case(
        "an offset so large that adding it overflows",
        view_edit(
            "\"componentType\":5123,\"count\":3",
            "\"byteOffset\":9007199254740991,\"componentType\":5123,\"count\":3",
        ),
        bounds,
    );
    let json = triangle_json(None);
    bounds_case(
        "the buffer data is shorter than its declared length",
        with_buffer(&json, &triangle_bytes()[..40], 44),
        bounds,
    );
    for stride in ["2", "13", "8"] {
        bounds_case(
            &format!("stride {stride}"),
            view_edit(
                "\"byteOffset\":0,\"byteLength\":36",
                &format!("\"byteOffset\":0,\"byteLength\":36,\"byteStride\":{stride}"),
            ),
            bounds,
        );
    }
    let mut late = triangle_bytes();
    late[36..38].copy_from_slice(&7_u16.to_le_bytes());
    bounds_case(
        "an index past the vertex count",
        with_buffer(&json, &late, 44),
        bounds,
    );
    bounds_case(
        "an accessor names a view that does not exist",
        view_edit("\"bufferView\":1,", "\"bufferView\":9,"),
        damaged,
    );
    bounds_case(
        "positions as unsigned shorts",
        view_edit(
            "\"bufferView\":0,\"componentType\":5126",
            "\"bufferView\":0,\"componentType\":5123",
        ),
        damaged,
    );
    bounds_case(
        "a normalised flag on floats",
        view_edit(
            "\"bufferView\":0,\"componentType\":5126",
            "\"bufferView\":0,\"normalized\":true,\"componentType\":5126",
        ),
        damaged,
    );
    bounds_case(
        "a signed 32-bit component",
        view_edit("\"componentType\":5123", "\"componentType\":5124"),
        damaged,
    );
    bounds_case(
        "an index count that is not a multiple of three",
        view_edit(
            "\"count\":3,\"type\":\"SCALAR\"",
            "\"count\":2,\"type\":\"SCALAR\"",
        ),
        damaged,
    );
}

#[test]
fn a_stride_that_fits_is_read_with_its_gaps() {
    let mut bytes = Vec::new();
    for value in [
        0.0_f32, 0.0, 0.0, 9.0, 1.0, 0.0, 0.0, 9.0, 0.0, 1.0, 0.0, 9.0,
    ] {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes.extend_from_slice(&[0, 0, 1, 0, 2, 0]);
    let json = triangle_json(None)
        .replace(
            "\"byteOffset\":0,\"byteLength\":36",
            "\"byteOffset\":0,\"byteLength\":48,\"byteStride\":16",
        )
        .replace(
            "\"byteOffset\":36,\"byteLength\":6",
            "\"byteOffset\":48,\"byteLength\":6",
        );
    let model = model(with_buffer(&json, &bytes, 54).as_bytes());
    assert_eq!(
        model.meshes[0].positions,
        vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]
    );
}

#[test]
fn the_edges_of_index_and_stride_checks_are_exact() {
    let json = triangle_json(None);
    let mut at_count = triangle_bytes();
    at_count[36..38].copy_from_slice(&3_u16.to_le_bytes());
    let text = with_buffer(&json, &at_count, 44);
    assert_eq!(
        code(text.as_bytes()),
        "ATL-IMPORT-0009",
        "an index equal to the vertex count"
    );
    let mut last = triangle_bytes();
    last[36..38].copy_from_slice(&2_u16.to_le_bytes());
    assert!(import(with_buffer(&json, &last, 44).as_bytes()).is_ok());
    let tight = json.replace(
        "\"byteOffset\":0,\"byteLength\":36",
        "\"byteOffset\":0,\"byteLength\":36,\"byteStride\":12",
    );
    assert!(import(with_buffer(&tight, &triangle_bytes(), 44).as_bytes()).is_ok());
    let exact = json.replace(
        "\"byteOffset\":36,\"byteLength\":6",
        "\"byteOffset\":36,\"byteLength\":5",
    );
    assert_eq!(
        code(with_buffer(&exact, &triangle_bytes(), 44).as_bytes()),
        "ATL-IMPORT-0009",
        "one byte short"
    );
}

#[test]
fn a_view_may_end_at_its_buffer_but_not_one_byte_after() {
    let json = triangle_json(None);
    let at_end = json.replace(
        "\"byteOffset\":36,\"byteLength\":6",
        "\"byteOffset\":36,\"byteLength\":8",
    );
    assert!(import(with_buffer(&at_end, &triangle_bytes(), 44).as_bytes()).is_ok());
    let past = json.replace(
        "\"byteOffset\":36,\"byteLength\":6",
        "\"byteOffset\":36,\"byteLength\":9",
    );
    assert_eq!(
        code(with_buffer(&past, &triangle_bytes(), 44).as_bytes()),
        "ATL-IMPORT-0009"
    );
}

#[test]
fn nan_in_the_normals_is_refused_too() {
    let mut bytes = triangle_bytes();
    for value in [f32::NAN, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0] {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    let json = triangle_json(None)
        .replace("\"POSITION\":0}", "\"POSITION\":0,\"NORMAL\":2}")
        .replace(
            "\"byteLength\":6}]",
            "\"byteLength\":6},{\"buffer\":0,\"byteOffset\":44,\"byteLength\":36}]",
        )
        .replace(
            "\"type\":\"SCALAR\"}]",
            "\"type\":\"SCALAR\"},{\"bufferView\":2,\"componentType\":5126,\"count\":3,\"type\":\"VEC3\"}]",
        );
    let ok = with_buffer(&json, &bytes, bytes.len());
    assert_eq!(code(ok.as_bytes()), "ATL-IMPORT-0010");
    bytes[44..48].copy_from_slice(&0.0_f32.to_le_bytes());
    let model = model(with_buffer(&json, &bytes, bytes.len()).as_bytes());
    assert_eq!(model.meshes[0].normals.len(), 3);
}

#[test]
fn nan_and_infinity_in_positions_are_refused() {
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let mut bytes = triangle_bytes();
        bytes[4..8].copy_from_slice(&bad.to_le_bytes());
        let text = with_buffer(&triangle_json(None), &bytes, 44);
        let error = import(text.as_bytes()).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-IMPORT-0010", "{bad}");
    }
}

#[test]
fn products_are_identical_across_repeated_imports_and_thread_counts() {
    let bytes = glb(&nodes_json(), &triangle_bytes());
    let reference = import(&bytes).unwrap();
    for threads in [1_usize, 2, 4, 8] {
        let results: Vec<ModelAsset> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..threads)
                .map(|_| {
                    scope.spawn(|| (0..5).map(|_| import(&bytes).unwrap()).next_back().unwrap())
                })
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        for result in results {
            assert_eq!(result, reference, "{threads} threads");
            assert_eq!(result.content_hash, reference.content_hash);
        }
    }
}

#[test]
fn the_order_of_keys_in_the_file_does_not_change_the_products() {
    let one = triangle_gltf();
    let two = one.replace("\"asset\":{\"version\":\"2.0\"},", "").replace(
        "\"scene\":0,",
        "\"scene\":0,\"asset\":{\"version\":\"2.0\"},",
    );
    assert_ne!(one, two);
    assert_eq!(model(one.as_bytes()), model(two.as_bytes()));
}

#[test]
fn a_file_that_is_neither_json_nor_a_container_is_a_coded_error() {
    for bytes in [&b""[..], b"{", b"[]", b"glTF", b"not a model at all"] {
        assert_eq!(code(bytes), "ATL-IMPORT-0007", "{bytes:?}");
    }
    let wrong_version = triangle_gltf().replace("\"version\":\"2.0\"", "\"version\":\"1.0\"");
    assert_eq!(code(wrong_version.as_bytes()), "ATL-IMPORT-0007");
}

#[test]
fn the_importer_is_found_for_both_extensions() {
    let set = crate::ImporterSet::standard();
    for name in ["a/b.gltf", "c.GLB"] {
        assert_eq!(set.find(name).unwrap().id(), "atlas.model.gltf");
    }
}
