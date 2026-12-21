//! Imported models drawn on the GPU with their texture (skipped with no adapter); the
//! conversion itself is tested in `atlas-scene-render`.

use atlas_import::{GltfImporter, ImportSettings, Imported, Importer, ModelAsset};
use atlas_math::Mat4;

use super::model::{add, convert, items};

fn base64(bytes: &[u8]) -> String {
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
  "textures": [{{ "source": 0 }}],
  "materials": [{{ "name": "Paint", "pbrMetallicRoughness": {{ "baseColorFactor": [0.5, 1.0, 1.0, 1.0], "baseColorTexture": {{ "index": 0 }} }} }}],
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
fn a_textured_model_is_drawn_with_its_texture() {
    let Ok(gpu) = atlas_rhi::Gpu::shared_headless() else {
        eprintln!("skipping GPU test: no adapter");
        return;
    };
    let mut view = super::state::ViewState::default();
    add(
        &mut view.meshes,
        "tri",
        convert(&triangle(), "tri", &mut no_files),
    );
    let mut placed = items(&view.meshes, "ent_model", "tri", Mat4::IDENTITY);
    placed.truncate(1); // the second part covers the same triangle in white
    view.draw.set_entity("ent_model", placed);
    let bounds = view.bounds().unwrap();
    view.camera_op(|c| {
        c.yaw = 0.0;
        c.pitch = 0.0;
        c.frame(&bounds, 1.0);
    });
    let rgba = super::render::render_offscreen(&gpu, &view, (64, 64)).unwrap();
    let red = rgba
        .chunks_exact(4)
        .filter(|p| {
            p[0] > 100
                && u16::from(p[1]) * 3 < u16::from(p[0])
                && u16::from(p[2]) * 3 < u16::from(p[0])
        })
        .count();
    assert!(red > 200, "the red texture shows: {red} pixels");
}

/// A binary glTF of the textured triangle with a JPEG base colour in its binary chunk.
fn jpeg_glb() -> Vec<u8> {
    let jpeg = include_bytes!("../../tests/data/red_8x8.jpg");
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
fn jpeg_base_colour_glb_imports_and_draws_textured() {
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
    let Ok(gpu) = atlas_rhi::Gpu::shared_headless() else {
        eprintln!("skipping GPU test: no adapter");
        return;
    };
    let mut view = super::state::ViewState::default();
    add(&mut view.meshes, "photo", model);
    let placed = items(&view.meshes, "ent_photo", "photo", Mat4::IDENTITY);
    view.draw.set_entity("ent_photo", placed);
    let bounds = view.bounds().unwrap();
    view.camera_op(|c| {
        c.yaw = 0.0;
        c.pitch = 0.0;
        c.frame(&bounds, 1.0);
    });
    let rgba = super::render::render_offscreen(&gpu, &view, (64, 64)).unwrap();
    let red = rgba
        .chunks_exact(4)
        .filter(|p| {
            p[0] > 100
                && u16::from(p[1]) * 3 < u16::from(p[0])
                && u16::from(p[2]) * 3 < u16::from(p[0])
        })
        .count();
    assert!(red > 200, "the red JPEG shows: {red} pixels");
}
