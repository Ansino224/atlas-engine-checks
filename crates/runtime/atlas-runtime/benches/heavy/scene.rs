//! The heavy scene (RS-12 of the scale plan, first version), generated from a seed as an ordinary
//! project folder: a pile of bodies that never sleep, point lights over a field of static
//! instances, and a model with four pictures that a run spawns when it is told to
//! ([`Spawner`]). There is no streaming: the scene is loaded whole.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use atlas_core::{AtlasError, Result};
use atlas_image::inflate::{adler32, crc32};
use atlas_math::{Pcg32, Transform, Vec3};
use atlas_runtime::Project;
use atlas_scene::{LocalTransform, Mesh};
use atlas_sim::System;

/// How much of everything a scene has, and how it is measured.
#[derive(Clone, Copy, Debug)]
pub struct Sizes {
    /// Bodies of the pile.
    pub bodies: usize,
    /// Point lights.
    pub lights: usize,
    /// Static instances.
    pub instances: usize,
    /// Triangles of each of the two parts of the model.
    pub triangles: usize,
    /// The side of the model's pictures, in texels.
    pub picture: u32,
    /// Ticks before the first figure: the pile is in full contact.
    pub settle: usize,
    /// Ticks of each figure of the pile, and frames before the spawn.
    pub ticks: usize,
    /// Frames of each other figure.
    pub samples: usize,
    /// The size of a drawn frame.
    pub frame: (u32, u32),
    /// What a frame may take.
    pub budget: Duration,
}

/// The colour of a body (red, green, blue): no static instance has it.
pub const BODY: [f32; 3] = [1.0, 0.5, 0.25];
/// The model a run spawns.
const MODEL: &str = "assets/statue.gltf";
/// Metres between two static instances.
const APART: f64 = 2.0;

/// The side, in things, of the smallest square grid that holds `n`.
fn side(n: usize) -> usize {
    (n as f64).sqrt().ceil().max(1.0) as usize
}

/// Half the side of the field of static instances, in metres; its middle is the origin.
#[must_use]
pub fn half_field(sizes: &Sizes) -> f64 {
    side(sizes.instances) as f64 * APART / 2.0
}

/// The scene document of `sizes` for `seed`.
#[must_use]
pub fn scene_text(sizes: &Sizes, seed: u64) -> String {
    let mut rng = Pcg32::new(seed, 0);
    let half = half_field(sizes);
    let mut out = String::from("//! atlas scene 1\n{ entities: [\n");
    let collider = |half: [f64; 3]| {
        let [x, y, z] = half;
        format!(
            "Collider: {{ shape: \"box\", half_extents: {{ x: {x:?}, y: {y:?}, z: {z:?} }}, \
             radius: 0.0, half_height: 0.0, boxes: [], friction: 0.5, restitution: 0.0, \
             density: 1000.0 }}"
        )
    };
    let _ = writeln!(
        out,
        "  {{ id: \"ent_camera\", transform: {{ position: [0.0, 20.0, 40.0] }}, \
         Camera: {{ priority: 1, fov_y: 60.0, near: 0.1, far: 5000.0, ortho_height: 0.0 }} }},\n  \
         {{ id: \"ent_ground\", transform: {{ position: [0.0, -0.5, 0.0] }}, \
         RigidBody: {{ kind: \"static\", ccd: false }}, {} }},\n  \
         {{ id: \"ent_statue\", transform: {{ position: [0.0, 1.0, 30.0] }}, \
         Mesh: {{ path: \"assets/small.gltf\", texture: \"\", color: [] }} }},",
        collider([half + 50.0, 0.5, half + 50.0])
    );
    let body = collider([0.5; 3]);
    let look = {
        let [r, g, b] = BODY;
        format!("Look: {{ r: {r:?}, g: {g:?}, b: {b:?}, sx: 1.0, sy: 1.0, sz: 1.0 }}")
    };
    // A block of touching columns as high as it is wide, each layer shifted a little: it slumps.
    let wide = (sizes.bodies as f64).cbrt().ceil().max(1.0) as usize;
    for i in 0..sizes.bodies {
        let (x, z, layer) = (i % wide, i / wide % wide, i / (wide * wide));
        let shift = (layer % 3) as f64 * 0.2 + rng.next_f64() * 0.005;
        let _ = writeln!(
            out,
            "  {{ id: \"ent_b{i:06}\", transform: {{ position: [{:?}, {:?}, {:?}] }}, \
             RigidBody: {{ kind: \"dynamic\", ccd: false, can_sleep: false }}, {body}, \
             {look} }},",
            x as f64 * 1.01 + shift,
            0.505 + layer as f64 * 1.01,
            z as f64 * 1.01 + shift * 0.5,
        );
    }
    for i in 0..sizes.lights {
        let mut at = || (rng.next_f64() * 2.0 - 1.0) * half;
        let place = [at(), 4.0, at()];
        let _ = writeln!(
            out,
            "  {{ id: \"ent_l{i:06}\", transform: {{ position: {place:?} }}, \
             Light: {{ kind: \"point\", color: [1.0, 0.8, 0.6], intensity: 1000.0, range: 12.0, \
             inner_angle: 30.0, outer_angle: 45.0 }} }},",
        );
    }
    let row = side(sizes.instances);
    for i in 0..sizes.instances {
        let mut any = |from: f64, to: f64| from + rng.next_f64() * (to - from);
        let at = |n: usize| n as f64 * APART - half;
        let shape = if i % 2 == 0 { "box" } else { "sphere" };
        let _ = writeln!(
            out,
            "  {{ id: \"ent_s{i:06}\", transform: {{ position: [{:?}, 0.5, {:?}] }}, \
             Look: {{ r: {:.3}, g: 0.6, b: 0.3, sx: {:.3}, sy: {:.3}, sz: 1.0, \
             shape: \"{shape}\" }} }},",
            at(i % row) + any(0.0, 0.5),
            at(i / row) + any(0.0, 0.5),
            any(0.1, 0.9),
            any(0.5, 1.2),
            any(0.5, 2.0),
        );
    }
    out.push_str("] }\n");
    out
}

/// The project folder of a scene, in the temporary directory, removed on drop.
pub struct Folder(PathBuf);

impl Folder {
    /// Writes the project of `sizes` for `seed`, with the model a run spawns and a small one of
    /// the same materials that the scene shows, so the spawn makes no pipeline.
    pub fn new(sizes: &Sizes, seed: u64) -> Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("atlas-runtime-heavy-{}-{n}", std::process::id());
        let folder = Self(std::env::temp_dir().join(name));
        let _ = std::fs::remove_dir_all(&folder.0);
        for inner in ["scenes", "assets"] {
            std::fs::create_dir_all(folder.0.join(inner))?;
        }
        let write = |file: &str, text: &str| std::fs::write(folder.0.join(file), text);
        write(
            "project.atl",
            "//! atlas project 1\n{ name: \"heavy\", engine_api: \"0.1..0.2\", trust: \"full\", \
             entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n",
        )?;
        write("settings.atl", "//! atlas settings 1\n{}\n")?;
        write("scenes/main.atl", &scene_text(sizes, seed))?;
        write_model(&folder.0, "small", 4, 2, seed)?;
        write_model(&folder.0, "statue", sizes.picture, sizes.triangles, seed)?;
        Ok(folder)
    }

    /// Where it is.
    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Spawns the model in the next tick of its run, once each time it is asked.
#[derive(Clone, Default)]
pub struct Spawner(Arc<AtomicBool>);

impl Spawner {
    /// The next tick makes one.
    pub fn ask(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    /// Adds the system that makes it to `project`.
    pub fn add_to(&self, project: &mut Project) {
        let asked = Arc::clone(&self.0);
        project.add(System::new("heavy.spawn", move |ctx| {
            if asked.swap(false, Ordering::Relaxed) {
                let place = LocalTransform(Transform {
                    translation: Vec3::new(0.0, 3.0, 20.0),
                    ..Transform::default()
                });
                let mesh = Mesh {
                    path: MODEL.to_owned(),
                    ..Mesh::default()
                };
                ctx.world.spawn((place, mesh))?;
            }
            Ok(())
        }));
    }
}

/// An RGB PNG of noise, `side` by `side` texels, in stored blocks: noise costs what a photograph
/// costs to read, and three bytes a texel keep 2048 by 2048 under the 16 MiB a file may have
/// (`atlas_image::encode_png` writes four).
fn noise_png(side: u32, rng: &mut Pcg32) -> Result<Vec<u8>> {
    let too_large = |_| AtlasError::Internal("the picture is too large".into());
    let mut raw = Vec::new();
    for _ in 0..side {
        raw.push(0);
        raw.extend((0..side).flat_map(|_| rng.next_u32().to_le_bytes().into_iter().take(3)));
    }
    let mut zlib = vec![0x78, 0x01];
    let last = raw.len().div_ceil(0xFFFF) - 1;
    for (i, block) in raw.chunks(0xFFFF).enumerate() {
        zlib.push(u8::from(i == last));
        let len = u16::try_from(block.len()).map_err(too_large)?;
        zlib.extend(len.to_le_bytes());
        zlib.extend((!len).to_le_bytes());
        zlib.extend_from_slice(block);
    }
    zlib.extend(adler32(&raw).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let edge = side.to_be_bytes();
    let header = [&edge[..], &edge[..], &[8, 2, 0, 0, 0]].concat();
    for (kind, data) in [(b"IHDR", header), (b"IDAT", zlib), (b"IEND", Vec::new())] {
        out.extend(u32::try_from(data.len()).map_err(too_large)?.to_be_bytes());
        let body = [&kind[..], &data].concat();
        out.extend_from_slice(&body);
        out.extend(crc32(&body).to_be_bytes());
    }
    Ok(out)
}

/// Writes `assets/<name>.gltf` with its buffer (72 bytes a triangle) and its four pictures of
/// `side` by `side` texels: two parts of `triangles` triangles each, one with a colour and a
/// roughness picture, one with a colour and a normal picture.
fn write_model(dir: &Path, name: &str, side: u32, triangles: usize, seed: u64) -> Result<()> {
    let corners = triangles * 3;
    let mut buffer = Vec::with_capacity(corners * 24);
    for i in 0..corners {
        let (t, c) = (i / 3, i % 3);
        let at = |n: usize, far: bool| (n % 100) as f32 / 100.0 - 0.5 + if far { 0.2 } else { 0.0 };
        for v in [at(t, c == 1), at(t / 100, c == 2), 0.0] {
            buffer.extend(v.to_le_bytes());
        }
    }
    for i in 0..corners {
        for v in [(i % 2) as f32, (i / 2 % 2) as f32] {
            buffer.extend(v.to_le_bytes());
        }
    }
    for i in 0..corners {
        let i = u32::try_from(i).map_err(|_| AtlasError::Internal("too many corners".into()))?;
        buffer.extend(i.to_le_bytes());
    }
    let write = |file: String, bytes: &[u8]| std::fs::write(dir.join("assets").join(file), bytes);
    write(format!("{name}.bin"), &buffer)?;
    for picture in 0..4_u64 {
        let png = noise_png(side, &mut Pcg32::new(seed, picture + 1))?;
        write(format!("{name}{picture}.png"), &png)?;
    }
    let (positions, uvs, indices) = (corners * 12, corners * 8, corners * 4);
    let gltf = format!(
        r#"{{
  "asset": {{ "version": "2.0" }},
  "buffers": [{{ "byteLength": {len}, "uri": "{name}.bin" }}],
  "bufferViews": [
    {{ "buffer": 0, "byteOffset": 0, "byteLength": {positions} }},
    {{ "buffer": 0, "byteOffset": {positions}, "byteLength": {uvs} }},
    {{ "buffer": 0, "byteOffset": {at_indices}, "byteLength": {indices} }}
  ],
  "accessors": [
    {{ "bufferView": 0, "componentType": 5126, "count": {corners}, "type": "VEC3", "min": [-1, -1, 0], "max": [1, 1, 0] }},
    {{ "bufferView": 1, "componentType": 5126, "count": {corners}, "type": "VEC2" }},
    {{ "bufferView": 2, "componentType": 5125, "count": {corners}, "type": "SCALAR" }}
  ],
  "images": [{{ "uri": "{name}0.png" }}, {{ "uri": "{name}1.png" }}, {{ "uri": "{name}2.png" }}, {{ "uri": "{name}3.png" }}],
  "textures": [{{ "source": 0 }}, {{ "source": 1 }}, {{ "source": 2 }}, {{ "source": 3 }}],
  "materials": [
    {{ "name": "A", "pbrMetallicRoughness": {{ "baseColorTexture": {{ "index": 0 }}, "metallicRoughnessTexture": {{ "index": 1 }} }} }},
    {{ "name": "B", "normalTexture": {{ "index": 3 }}, "pbrMetallicRoughness": {{ "baseColorTexture": {{ "index": 2 }} }} }}
  ],
  "meshes": [{{ "name": "Body", "primitives": [
    {{ "attributes": {{ "POSITION": 0, "TEXCOORD_0": 1 }}, "indices": 2, "material": 0 }},
    {{ "attributes": {{ "POSITION": 0, "TEXCOORD_0": 1 }}, "indices": 2, "material": 1 }}
  ] }}],
  "nodes": [{{ "mesh": 0 }}],
  "scenes": [{{ "nodes": [0] }}],
  "scene": 0
}}"#,
        len = buffer.len(),
        at_indices = positions + uvs,
    );
    write(format!("{name}.gltf"), gltf.as_bytes())?;
    Ok(())
}
