//! Imported models: a glTF made in the test (a triangle in two primitives, a material with a
//! base colour and an embedded texture) converted with exact counts and index order, placed at
//! an entity; node hierarchies composed in `f64`; a JPEG base colour.

#![expect(
    clippy::float_cmp,
    reason = "the expected values are exact by construction"
)]

use atlas_import::{GltfImporter, ImportSettings, Imported, Importer, ModelAsset};
use atlas_math::{Mat4, Vec3};

use crate::items::Shape;
use crate::meshes::MeshLibrary;
use crate::model::{add, convert, items};

pub(crate) fn base64(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(ABC[((n >> (18 - 6 * i)) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// A red 2 by 2 picture.
fn red_png() -> Vec<u8> {
    let rgba = [255, 0, 0, 255].repeat(4);
    atlas_image::encode_png(2, 2, &rgba).unwrap()
}

/// One triangle in the xy plane (no normals), drawn by two primitives: the first with a
/// textured material, the second with its indices reversed and no material.
fn triangle() -> ModelAsset {
    triangle_with("")
}

/// [`triangle`] with `extra` (JSON members ending in a comma) in its material.
fn triangle_with(extra: &str) -> ModelAsset {
    triangle_textured(extra, r#""textures": [{ "source": 0 }]"#)
}

/// [`triangle_with`] with `textures` (the JSON member, samplers included) as its textures.
fn triangle_textured(extra: &str, textures: &str) -> ModelAsset {
    let mut buf = Vec::new();
    for v in [0.0_f32, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 2.0, 0.0] {
        buf.extend_from_slice(&v.to_le_bytes());
    }
    for v in [0.0_f32, 1.0, 1.0, 1.0, 0.0, 0.0] {
        buf.extend_from_slice(&v.to_le_bytes());
    }
    for i in [0_u16, 1, 2, 2, 1, 0] {
        buf.extend_from_slice(&i.to_le_bytes());
    }
    let json = format!(
        r#"{{
  "asset": {{ "version": "2.0" }},
  "buffers": [{{ "byteLength": {len}, "uri": "data:application/octet-stream;base64,{data}" }}],
  "bufferViews": [
    {{ "buffer": 0, "byteOffset": 0, "byteLength": 36 }},
    {{ "buffer": 0, "byteOffset": 36, "byteLength": 24 }},
    {{ "buffer": 0, "byteOffset": 60, "byteLength": 6 }},
    {{ "buffer": 0, "byteOffset": 66, "byteLength": 6 }}
  ],
  "accessors": [
    {{ "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [2, 2, 0] }},
    {{ "bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC2" }},
    {{ "bufferView": 2, "componentType": 5123, "count": 3, "type": "SCALAR" }},
    {{ "bufferView": 3, "componentType": 5123, "count": 3, "type": "SCALAR" }}
  ],
  "images": [{{ "name": "red", "uri": "data:image/png;base64,{png}" }}],
  {textures},
  "materials": [{{ "name": "Paint", {extra} "pbrMetallicRoughness": {{ "baseColorFactor": [0.5, 1.0, 1.0, 1.0], "baseColorTexture": {{ "index": 0 }} }} }}],
  "meshes": [{{ "name": "Tri", "primitives": [
    {{ "attributes": {{ "POSITION": 0, "TEXCOORD_0": 1 }}, "indices": 2, "material": 0 }},
    {{ "attributes": {{ "POSITION": 0 }}, "indices": 3 }}
  ] }}],
  "nodes": [{{ "mesh": 0 }}],
  "scenes": [{{ "nodes": [0] }}],
  "scene": 0
}}"#,
        len = buf.len(),
        data = base64(&buf),
        png = base64(&red_png()),
        extra = extra,
        textures = textures,
    );
    match GltfImporter::default()
        .import(json.as_bytes(), &ImportSettings::default())
        .unwrap()
    {
        Imported::Model(m) => m,
        other => panic!("not a model: {other:?}"),
    }
}

fn no_files(_: &str) -> Option<atlas_import::TextureAsset> {
    None
}

#[test]
fn a_model_converts_to_parts_with_exact_counts_and_index_order() {
    let asset = triangle();
    let model = convert(&asset, "tri", &mut no_files);
    assert_eq!(model.parts.len(), 2);
    let first = &model.parts[0];
    assert_eq!(first.mesh.positions.len(), 3);
    assert_eq!(first.mesh.positions[1], [2.0, 0.0, 0.0]);
    assert_eq!(first.mesh.indices, [0, 1, 2]);
    assert_eq!(first.mesh.uvs, [[0.0, 1.0], [1.0, 1.0], [0.0, 0.0]]);
    assert_eq!(
        first.mesh.normals,
        [[0.0, 0.0, 1.0]; 3],
        "missing normals come from the faces"
    );
    assert_eq!(first.color, [0.5, 1.0, 1.0, 1.0]);
    let second = &model.parts[1];
    assert_eq!(second.mesh.indices, [2, 1, 0]);
    assert!(second.mesh.uvs.is_empty());
    assert_eq!(second.color, [1.0; 4], "no material: white");
    assert_eq!(second.texture, None);
    assert!(first.mesh.validate().is_ok() && second.mesh.validate().is_ok());
    // The texture is embedded, decoded and named after the model.
    assert_eq!(model.textures.len(), 1);
    let (name, texture) = &model.textures[0];
    assert_eq!(first.texture.as_deref(), Some(name.as_str()));
    assert!(name.starts_with("tri/"), "{name}");
    assert_eq!((texture.width, texture.height), (2, 2));
    assert!(texture.srgb);
    assert_eq!(&texture.rgba[..4], &[255, 0, 0, 255]);
}

#[test]
fn a_model_is_placed_at_an_entity_one_item_per_part() {
    let mut library = MeshLibrary::default();
    add(
        &mut library,
        "tri",
        convert(&triangle(), "tri", &mut no_files),
    );
    let world = Mat4::from_translation(Vec3::new(1.0, 2.0, 3.0));
    let placed = items(&library, "ent_model", "tri", world);
    assert_eq!(placed.len(), 2);
    assert_eq!(
        placed[1].shape,
        Shape::Model {
            model: "tri".into(),
            part: 1
        }
    );
    assert_eq!(placed[0].matrix, world);
    let bounds = library.bounds(&placed[0].shape).unwrap();
    assert_eq!(
        (bounds.min, bounds.max),
        (Vec3::ZERO, Vec3::new(2.0, 2.0, 0.0))
    );
    assert!(items(&library, "ent_model", "nothing", world).is_empty());
}

/// A model of two one-triangle meshes, `Tri` ((0 0 0), (1 0 0), (0 1 0)) and `Unused` (the
/// same triangle), under the `nodes` and `scenes` given (`scene` is the top-level field, empty
/// for none), imported with the unit factor `unit`.
fn with_nodes(nodes: &str, scenes: &str, scene: &str, unit: f64) -> ModelAsset {
    let mut buf = Vec::new();
    for v in [0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
        buf.extend_from_slice(&v.to_le_bytes());
    }
    for i in [0_u16, 1, 2] {
        buf.extend_from_slice(&i.to_le_bytes());
    }
    let json = format!(
        r#"{{
  "asset": {{ "version": "2.0" }},
  "buffers": [{{ "byteLength": {len}, "uri": "data:application/octet-stream;base64,{data}" }}],
  "bufferViews": [
    {{ "buffer": 0, "byteOffset": 0, "byteLength": 36 }},
    {{ "buffer": 0, "byteOffset": 36, "byteLength": 6 }}
  ],
  "accessors": [
    {{ "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3", "min": [0, 0, 0], "max": [1, 1, 0] }},
    {{ "bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR" }}
  ],
  "meshes": [
    {{ "name": "Tri", "primitives": [{{ "attributes": {{ "POSITION": 0 }}, "indices": 1 }}] }},
    {{ "name": "Unused", "primitives": [{{ "attributes": {{ "POSITION": 0 }}, "indices": 1 }}] }}
  ],
  "nodes": {nodes},
  "scenes": {scenes}{scene}
}}"#,
        len = buf.len(),
        data = base64(&buf),
    );
    let settings = ImportSettings {
        unit_scale: unit,
        ..ImportSettings::default()
    };
    match GltfImporter::default()
        .import(json.as_bytes(), &settings)
        .unwrap()
    {
        Imported::Model(m) => m,
        other => panic!("not a model: {other:?}"),
    }
}

/// The corners of the box around a part, in the model's frame.
fn corners(part: &crate::meshes::ModelPart) -> (Vec3, Vec3) {
    let b = crate::meshes::mesh_bounds(&part.mesh);
    (b.min, b.max)
}

fn near(a: Vec3, b: Vec3) -> bool {
    (a - b).abs().max_element() < 1e-6
}

#[test]
fn nodes_reusing_one_mesh_draw_two_parts_at_their_transforms() {
    // The audit's `pair.gltf`: a parent at y = 1 scaled 2, two children using one mesh.
    let asset = with_nodes(
        r#"[{ "name": "Pair", "translation": [0, 1, 0], "scale": [2, 2, 2], "children": [1, 2] },
            { "mesh": 0, "translation": [-1.5, 0, 0] },
            { "mesh": 0, "translation": [1.5, 0, 0] }]"#,
        r#"[{ "nodes": [0] }]"#,
        "",
        1.0,
    );
    let model = convert(&asset, "pair", &mut no_files);
    assert_eq!(model.parts.len(), 2, "one part per node and primitive");
    let (min, max) = corners(&model.parts[0]);
    assert!(near(min, Vec3::new(-3.0, 1.0, 0.0)), "{min}");
    assert!(near(max, Vec3::new(-1.0, 3.0, 0.0)), "{max}");
    let (min, max) = corners(&model.parts[1]);
    assert!(near(min, Vec3::new(3.0, 1.0, 0.0)), "{min}");
    assert!(near(max, Vec3::new(5.0, 3.0, 0.0)), "{max}");
    assert_eq!(model.parts[1].matrix.w_axis.x, 3.0);
    assert_eq!(model.parts[1].matrix.x_axis.x, 2.0);
    let mut library = MeshLibrary::default();
    add(&mut library, "pair", model);
    let placed = items(&library, "ent_pair", "pair", Mat4::IDENTITY);
    assert_eq!(placed.len(), 2, "two items for the one entity");
    let bounds = library.bounds(&placed[1].shape).unwrap();
    assert!(near(bounds.min, Vec3::new(3.0, 1.0, 0.0)));
}

#[test]
fn child_node_transform_composes_with_parent_in_f64() {
    let asset = with_nodes(
        r#"[{ "translation": [0.1, 0, 0], "children": [1] }, { "mesh": 0, "translation": [0.2, 0, 0] }]"#,
        r#"[{ "nodes": [0] }]"#,
        "",
        1.0,
    );
    let model = convert(&asset, "chain", &mut no_files);
    let x = model.parts[0].matrix.w_axis.x;
    assert_eq!(x.to_bits(), (0.2_f64 + 0.1).to_bits(), "summed in f64: {x}");
    assert_ne!(x, f64::from(0.1_f32 + 0.2_f32), "not in f32");
    // A non-uniform parent scale over a rotated child shears: the matrix keeps it.
    let half = std::f64::consts::FRAC_1_SQRT_2;
    let nodes = format!(
        r#"[{{ "scale": [2, 1, 1], "children": [1] }}, {{ "mesh": 0, "rotation": [0, 0, {half}, {half}] }}]"#
    );
    let asset = with_nodes(&nodes, r#"[{ "nodes": [0] }]"#, "", 1.0);
    let part = &convert(&asset, "shear", &mut no_files).parts[0];
    let at = |i: usize| {
        let p = part.mesh.positions[i];
        Vec3::new(f64::from(p[0]), f64::from(p[1]), f64::from(p[2]))
    };
    assert!(near(at(1), Vec3::new(0.0, 1.0, 0.0)), "{}", at(1));
    assert!(near(at(2), Vec3::new(-2.0, 0.0, 0.0)), "{}", at(2));
}

#[test]
fn unit_factor_applies_to_node_positions() {
    let asset = with_nodes(
        r#"[{ "translation": [0, 200, 0], "children": [1] }, { "mesh": 0, "translation": [100, 0, 0] }]"#,
        r#"[{ "nodes": [0] }]"#,
        "",
        0.01,
    );
    let part = &convert(&asset, "cm", &mut no_files).parts[0];
    let t = part.matrix.w_axis;
    assert!(
        near(Vec3::new(t.x, t.y, t.z), Vec3::new(1.0, 2.0, 0.0)),
        "{t}"
    );
    let (min, max) = corners(part);
    assert!(near(min, Vec3::new(1.0, 2.0, 0.0)), "{min}");
    assert!(
        near(max, Vec3::new(1.01, 2.01, 0.0)),
        "the mesh is scaled too: {max}"
    );
}

#[test]
fn scene_node_selection_is_honoured() {
    let nodes =
        r#"[{ "mesh": 0, "translation": [10, 0, 0] }, { "mesh": 0, "translation": [-10, 0, 0] }]"#;
    let scenes = r#"[{ "nodes": [0] }, { "nodes": [1] }]"#;
    let chosen = convert(
        &with_nodes(nodes, scenes, r#", "scene": 1"#, 1.0),
        "m",
        &mut no_files,
    );
    assert_eq!(chosen.parts.len(), 1, "only the chosen scene");
    assert_eq!(chosen.parts[0].matrix.w_axis.x, -10.0);
    let first = convert(&with_nodes(nodes, scenes, "", 1.0), "m", &mut no_files);
    assert_eq!(first.parts.len(), 1);
    assert_eq!(
        first.parts[0].matrix.w_axis.x, 10.0,
        "no `scene`: the first one"
    );
}

#[test]
fn unused_mesh_is_not_drawn() {
    let asset = with_nodes(
        r#"[{ "mesh": 0 }, { "name": "Empty" }]"#,
        r#"[{ "nodes": [0, 1] }]"#,
        "",
        1.0,
    );
    assert_eq!(asset.meshes.len(), 2, "both meshes are imported");
    let model = convert(&asset, "m", &mut no_files);
    assert_eq!(
        model.parts.len(),
        1,
        "the unused mesh and the empty node draw nothing"
    );
}

#[test]
fn a_mirroring_node_keeps_the_faces_outward() {
    let asset = with_nodes(
        r#"[{ "mesh": 0, "scale": [-1, 1, 1] }]"#,
        r#"[{ "nodes": [0] }]"#,
        "",
        1.0,
    );
    let part = &convert(&asset, "m", &mut no_files).parts[0];
    assert_eq!(
        part.mesh.indices,
        [0, 2, 1],
        "the winding is turned with the mirror"
    );
    assert_eq!(
        part.mesh.normals,
        [[0.0, 0.0, 1.0]; 3],
        "the face still looks at +z"
    );
}

#[test]
fn a_mirroring_node_mirrors_the_normals_of_its_mesh() {
    let nodes = r#"[{ "mesh": 0, "scale": [-1, 1, 1] }]"#;
    let mut asset = with_nodes(nodes, r#"[{ "nodes": [0] }]"#, "", 1.0);
    asset.meshes[0].normals = vec![[0.6, 0.0, 0.8]; 3];
    let part = &convert(&asset, "m", &mut no_files).parts[0];
    for normal in &part.mesh.normals {
        let [x, y, z] = *normal;
        let near = (x + 0.6).abs() < 1e-6 && y.abs() < 1e-6 && (z - 0.8).abs() < 1e-6;
        assert!(near, "mirrored along x, not turned inside out: {normal:?}");
    }
}

#[test]
fn a_node_with_no_size_along_an_axis_is_drawn_flat() {
    let drawn = |scale: &str| {
        let nodes = format!(r#"[{{ "mesh": 0, "scale": {scale} }}]"#);
        let mut asset = with_nodes(&nodes, r#"[{ "nodes": [0] }]"#, "", 1.0);
        asset.meshes[0].normals = vec![[0.6, 0.0, 0.8]; 3];
        convert(&asset, "m", &mut no_files).parts[0].clone()
    };
    // Squashed along x: a sheet that looks along x, twice as high.
    let flat = drawn("[0, 2, 1]");
    assert_eq!(corners(&flat), (Vec3::ZERO, Vec3::new(0.0, 2.0, 0.0)));
    assert_eq!(flat.mesh.normals, [[1.0, 0.0, 0.0]; 3]);
    // No size at all, how a tool hides a thing: nothing to see, and not a thing at full size.
    let hidden = drawn("[0, 0, 0]");
    assert_eq!(corners(&hidden), (Vec3::ZERO, Vec3::ZERO));
    assert!(hidden.mesh.normals.iter().flatten().all(|n| n.is_finite()));
}

/// A binary glTF of the textured triangle with a JPEG base colour in its binary chunk.
fn jpeg_glb() -> Vec<u8> {
    let jpeg = include_bytes!("../tests/data/red_8x8.jpg");
    let mut bin = Vec::new();
    for v in [0.0_f32, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 2.0, 0.0] {
        bin.extend_from_slice(&v.to_le_bytes());
    }
    for v in [0.0_f32, 1.0, 1.0, 1.0, 0.0, 0.0] {
        bin.extend_from_slice(&v.to_le_bytes());
    }
    for i in [0_u16, 1, 2, 0] {
        bin.extend_from_slice(&i.to_le_bytes());
    }
    bin.extend_from_slice(jpeg);
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let mut json = format!(
        r#"{{"asset":{{"version":"2.0"}},"buffers":[{{"byteLength":{len}}}],
"bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":36}},{{"buffer":0,"byteOffset":36,"byteLength":24}},
{{"buffer":0,"byteOffset":60,"byteLength":6}},{{"buffer":0,"byteOffset":68,"byteLength":{jpeg_len}}}],
"accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[2,2,0]}},
{{"bufferView":1,"componentType":5126,"count":3,"type":"VEC2"}},{{"bufferView":2,"componentType":5123,"count":3,"type":"SCALAR"}}],
"images":[{{"name":"photo","bufferView":3,"mimeType":"image/jpeg"}}],"textures":[{{"source":0}}],
"materials":[{{"name":"Photo","pbrMetallicRoughness":{{"baseColorTexture":{{"index":0}}}}}}],
"meshes":[{{"name":"Tri","primitives":[{{"attributes":{{"POSITION":0,"TEXCOORD_0":1}},"indices":2,"material":0}}]}}],
"nodes":[{{"mesh":0}}],"scenes":[{{"nodes":[0]}}],"scene":0}}"#,
        len = bin.len(),
        jpeg_len = jpeg.len(),
    )
    .into_bytes();
    while json.len() % 4 != 0 {
        json.push(b' ');
    }
    let word = |n: usize| u32::try_from(n).unwrap().to_le_bytes();
    let mut out = b"glTF".to_vec();
    out.extend_from_slice(&2_u32.to_le_bytes());
    out.extend_from_slice(&word(12 + 8 + json.len() + 8 + bin.len()));
    out.extend_from_slice(&word(json.len()));
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json);
    out.extend_from_slice(&word(bin.len()));
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(&bin);
    out
}

#[test]
fn jpeg_base_colour_glb_imports_as_the_part_texture() {
    let asset = match GltfImporter::default()
        .import(&jpeg_glb(), &ImportSettings::default())
        .unwrap()
    {
        Imported::Model(m) => m,
        other => panic!("not a model: {other:?}"),
    };
    assert!(asset.notes.is_empty(), "{:?}", asset.notes);
    let model = convert(&asset, "photo", &mut no_files);
    assert_eq!(model.textures.len(), 1, "the JPEG is the part's texture");
    let (name, texture) = &model.textures[0];
    assert_eq!(model.parts[0].texture.as_deref(), Some(name.as_str()));
    assert_eq!((texture.width, texture.height), (8, 8));
    assert!(texture.srgb);
}

#[test]
fn a_double_sided_material_makes_a_double_sided_part() {
    let mut asset = triangle();
    let model = convert(&asset, "tri", &mut no_files);
    assert!(model.parts.iter().all(|p| !p.mesh.double_sided));
    asset.materials[0].double_sided = true;
    let model = convert(&asset, "tri", &mut no_files);
    assert!(model.parts[0].mesh.double_sided, "glTF doubleSided is kept");
    assert!(
        !model.parts[1].mesh.double_sided,
        "no material: single-sided"
    );
}

#[test]
fn gltf_alpha_mode_is_read() {
    use atlas_render::AlphaMode;
    let alpha = |extra: &str| {
        let model = convert(&triangle_with(extra), "tri", &mut no_files);
        // The first part has the material; the second has none and stays opaque.
        assert_eq!(model.parts[1].mesh.alpha, AlphaMode::Opaque);
        model.parts[0].mesh.alpha
    };
    assert_eq!(alpha(""), AlphaMode::Opaque);
    assert_eq!(
        alpha(r#""alphaMode": "OPAQUE", "alphaCutoff": 0.3,"#),
        AlphaMode::Opaque
    );
    assert_eq!(
        alpha(r#""alphaMode": "MASK", "alphaCutoff": 0.25,"#),
        AlphaMode::Mask { cutoff: 0.25 }
    );
    assert_eq!(
        alpha(r#""alphaMode": "MASK","#),
        AlphaMode::Mask { cutoff: 0.5 }
    );
    assert_eq!(alpha(r#""alphaMode": "BLEND","#), AlphaMode::Blend);
}

#[test]
fn transparent_texels_take_the_nearest_opaque_colour() {
    use crate::model::fix_alpha_border;
    // A 4 by 1 row: opaque red, then three clear texels of magenta; then a clear texel between
    // an opaque green and an opaque blue one.
    let mut row = vec![
        255, 0, 0, 255, 255, 0, 255, 0, 255, 0, 255, 0, 255, 0, 255, 0,
    ];
    fix_alpha_border(4, 1, &mut row);
    assert_eq!(
        row,
        vec![255, 0, 0, 255, 255, 0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0],
        "the colour spreads, the alpha stays"
    );
    let mut between = vec![0, 255, 0, 255, 255, 0, 255, 0, 0, 0, 255, 255];
    fix_alpha_border(3, 1, &mut between);
    assert_eq!(
        &between[4..8],
        &[0, 255, 0, 0],
        "the first nearest in reading order"
    );
    // Nothing opaque, or nothing clear: unchanged.
    let mut clear = vec![9, 8, 7, 0, 6, 5, 4, 0];
    fix_alpha_border(2, 1, &mut clear);
    assert_eq!(clear, vec![9, 8, 7, 0, 6, 5, 4, 0]);
    let mut opaque = vec![1, 2, 3, 255];
    fix_alpha_border(1, 1, &mut opaque);
    assert_eq!(opaque, vec![1, 2, 3, 255]);
}

#[test]
fn sampler_desc_from_gltf_sampler_nearest_clamp() {
    use atlas_render::{AddressMode, FilterMode, SamplerDesc};
    let asset = triangle_textured(
        "",
        r#""textures": [{ "source": 0, "sampler": 0 }],
  "samplers": [{ "magFilter": 9728, "minFilter": 9728, "wrapS": 33071, "wrapT": 33071 }]"#,
    );
    let model = convert(&asset, "tri", &mut no_files);
    let (name, data) = &model.textures[0];
    assert_eq!(model.parts[0].texture.as_deref(), Some(name.as_str()));
    assert_eq!(
        data.sampler,
        SamplerDesc::new(FilterMode::Nearest, AddressMode::Clamp)
    );
    // Without a sampler the texture keeps the default: trilinear and tiling.
    let plain = convert(&triangle(), "tri", &mut no_files);
    assert_eq!(plain.textures[0].1.sampler, SamplerDesc::default());
    // A picture file takes the sampler of its import settings.
    let settings = ImportSettings {
        sampler: atlas_import::TextureSampler {
            wrap_v: atlas_import::TextureWrap::Mirror,
            anisotropy: 8,
            ..atlas_import::TextureSampler::default()
        },
        ..ImportSettings::default()
    };
    let Imported::Texture(picture) = atlas_import::TextureImporter
        .import(&red_png(), &settings)
        .unwrap()
    else {
        panic!("a texture")
    };
    let data = crate::model::texture_data(&picture);
    assert_eq!(data.sampler.address_v, AddressMode::Mirror);
    assert_eq!(data.sampler.anisotropy, 8);
}

#[test]
fn pbr_material_from_gltf_metallic_roughness() {
    let extra = r#""emissiveFactor": [0.5, 0.25, 0.0], "normalTexture": { "index": 0, "scale": 0.5 }, "occlusionTexture": { "index": 0, "strength": 0.75 },"#;
    let asset = triangle_textured(extra, r#""textures": [{ "source": 0 }], "samplers": []"#);
    let asset = ModelAsset {
        materials: asset
            .materials
            .iter()
            .map(|m| atlas_import::MaterialProduct {
                metallic: 0.25,
                roughness: 0.6,
                ..m.clone()
            })
            .collect(),
        ..asset
    };
    let model = convert(&asset, "tri", &mut no_files);
    let first = &model.parts[0];
    let name = first
        .material
        .as_deref()
        .expect("the part has its material");
    assert_eq!(
        model.parts[1].material, None,
        "no material: the plain model"
    );
    let (_, data) = model
        .materials
        .iter()
        .find(|(n, _)| n == name)
        .expect("the material is in the model");
    let m = data.material;
    assert_eq!((m.metallic, m.roughness), (0.25, 0.6));
    assert_eq!(m.emissive, [0.5, 0.25, 0.0]);
    assert_eq!((m.normal_scale, m.occlusion_strength), (0.5, 0.75));
    // The base colour and its texture ride on the item (a `Mesh` override replaces them), so
    // the material's own factor is white.
    assert_eq!(m.base_colour, [1.0; 4]);
    assert_eq!(first.color, [0.5, 1.0, 1.0, 1.0]);
    // The normal and occlusion maps are data: their texture is read linear, apart from the
    // sRGB base colour of the same picture.
    let normal = data.normal_texture.as_deref().expect("a normal map");
    let (_, texture) = model.textures.iter().find(|(n, _)| n == normal).unwrap();
    assert!(!texture.srgb);
    assert_ne!(Some(normal), first.texture.as_deref());
    assert_eq!(data.occlusion_texture.as_deref(), Some(normal));
    // Tangents for the normal map, made where the file has none, unit and across the normal.
    assert_eq!(first.mesh.tangents.len(), first.mesh.positions.len());
    for (t, n) in first.mesh.tangents.iter().zip(&first.mesh.normals) {
        let dot = t[0] * n[0] + t[1] * n[1] + t[2] * n[2];
        assert!(dot.abs() < 1e-5 && (t[3].abs() - 1.0).abs() < 1e-6, "{t:?}");
    }
    // Resolved against renderer ids for an upload.
    let mut ids = |n: &str| Some(if n == normal { 7 } else { 9 });
    let resolved = data.resolve(&mut ids);
    assert_eq!(resolved.normal_texture, Some(7));
    assert_eq!(resolved.base_colour_texture, None);
    assert_eq!(resolved.metallic_roughness_texture, None);
}

#[test]
fn skinned_part_stays_in_bind_space_with_its_influences() {
    // AN-5: a skinned mesh ignores its node's transform (glTF; the joints place it) and keeps
    // its joints and weights for the renderer. The same mesh without a skin is placed.
    let nodes = r#"[{ "mesh": 0, "translation": [5, 0, 0] }]"#;
    let mut asset = with_nodes(nodes, r#"[{ "nodes": [0] }]"#, "", 1.0);
    let placed = convert(&asset, "plain", &mut no_files);
    assert!(placed.parts[0].mesh.skin.is_none());
    assert_eq!(placed.parts[0].mesh.positions[0][0], 5.0);
    let product = &mut asset.meshes[0];
    let count = product.positions.len();
    product.skeleton = Some("skeleton".into());
    product.joints = vec![[0, 1, 0, 0]; count];
    product.weights = vec![[0.75, 0.25, 0.0, 0.0]; count];
    let rest = product.positions.clone();
    let skinned = convert(&asset, "rig", &mut no_files);
    let mesh = &skinned.parts[0].mesh;
    assert_eq!(mesh.positions, rest, "bind space, not moved by the node");
    let skin = mesh.skin.as_ref().unwrap();
    assert_eq!(skin.joints, vec![[0, 1, 0, 0]; count]);
    assert_eq!(skin.weights, vec![[0.75, 0.25, 0.0, 0.0]; count]);
    // Influences of the wrong length are no skin.
    asset.meshes[0].weights.pop();
    assert!(convert(&asset, "broken", &mut no_files).parts[0]
        .mesh
        .skin
        .is_none());
}
