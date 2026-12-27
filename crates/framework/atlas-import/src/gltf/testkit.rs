//! Models written by the tests themselves: the text of a `.gltf`, the bytes of a `.glb`, an
//! in-memory file set for the importer context.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use atlas_core::Result;

use super::{GltfImporter, GltfLimits, ModelAsset};
use crate::context::ImportContext;
use crate::{ImportSettings, Imported, Importer};

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"; // fixed: standard base64

/// Base64 with padding, for `data:` URIs.
pub(crate) fn b64(bytes: &[u8]) -> String {
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let word = chunk.iter().enumerate().fold(0_u32, |word, (at, byte)| {
            word | u32::from(*byte) << (16 - 8 * at)
        });
        for at in 0..4 {
            if at <= chunk.len() {
                out.push(char::from(ALPHABET[(word >> (18 - 6 * at) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Three positions, three `u16` indices and two bytes of padding: 44 bytes.
pub(crate) fn triangle_bytes() -> Vec<u8> {
    let mut bytes = Vec::new();
    for value in [0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    for index in [0_u16, 1, 2] {
        bytes.extend_from_slice(&index.to_le_bytes());
    }
    bytes.extend_from_slice(&[0, 0]);
    bytes
}

/// A one-triangle model whose single buffer has the given `uri` field (`None` for a `.glb`).
pub(crate) fn triangle_json(uri: Option<&str>) -> String {
    let uri = uri.map_or(String::new(), |uri| format!(",\"uri\":\"{uri}\""));
    format!(
        "{{\"asset\":{{\"version\":\"2.0\"}},\"scene\":0,\"scenes\":[{{\"nodes\":[0]}}],\
\"nodes\":[{{\"name\":\"Tri\",\"mesh\":0}}],\
\"meshes\":[{{\"name\":\"Tri\",\"primitives\":[{{\"attributes\":{{\"POSITION\":0}},\"indices\":1,\"material\":0}}]}}],\
\"materials\":[{{\"name\":\"Paint\",\"pbrMetallicRoughness\":{{\"baseColorFactor\":[0.5,0.25,0.125,1],\"metallicFactor\":0.3,\"roughnessFactor\":0.7}},\"alphaMode\":\"MASK\",\"alphaCutoff\":0.4,\"doubleSided\":true}}],\
\"accessors\":[{{\"bufferView\":0,\"componentType\":5126,\"count\":3,\"type\":\"VEC3\"}},{{\"bufferView\":1,\"componentType\":5123,\"count\":3,\"type\":\"SCALAR\"}}],\
\"bufferViews\":[{{\"buffer\":0,\"byteOffset\":0,\"byteLength\":36}},{{\"buffer\":0,\"byteOffset\":36,\"byteLength\":6}}],\
\"buffers\":[{{\"byteLength\":44{uri}}}]}}"
    )
}

/// The triangle as a `.gltf` with its buffer embedded as a `data:` URI.
pub(crate) fn triangle_gltf() -> String {
    let uri = format!(
        "data:application/octet-stream;base64,{}",
        b64(&triangle_bytes())
    );
    triangle_json(Some(&uri))
}

/// A binary container with a JSON chunk and an optional binary chunk.
pub(crate) fn glb(json: &str, bin: &[u8]) -> Vec<u8> {
    let mut json = json.as_bytes().to_vec();
    while !json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    let mut bin = bin.to_vec();
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    let mut total = 12 + 8 + json.len();
    if !bin.is_empty() {
        total += 8 + bin.len();
    }
    let word = |value: usize| u32::try_from(value).unwrap().to_le_bytes();
    let mut out = b"glTF".to_vec();
    out.extend_from_slice(&2_u32.to_le_bytes());
    out.extend_from_slice(&word(total));
    out.extend_from_slice(&word(json.len()));
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json);
    if !bin.is_empty() {
        out.extend_from_slice(&word(bin.len()));
        out.extend_from_slice(b"BIN\0");
        out.extend_from_slice(&bin);
    }
    out
}

/// `json` (a model with the buffer of `triangle_json(None)`) with `bytes` embedded as its buffer,
/// which is declared `declared` bytes long.
pub(crate) fn with_buffer(json: &str, bytes: &[u8], declared: usize) -> String {
    let uri = format!("data:application/octet-stream;base64,{}", b64(bytes));
    let old = "\"buffers\":[{\"byteLength\":44}]";
    assert!(json.contains(old), "the model has no plain buffer");
    json.replace(
        old,
        &format!("\"buffers\":[{{\"byteLength\":{declared},\"uri\":\"{uri}\"}}]"),
    )
}

/// `json` with the members of `extra` (text such as `"images":[]`) added to the top level.
pub(crate) fn with_top(json: &str, extra: &str) -> String {
    let body = json.strip_suffix('}').unwrap();
    format!("{body},{extra}}}")
}

/// The triangle as a `.glb`.
pub(crate) fn triangle_glb() -> Vec<u8> {
    glb(&triangle_json(None), &triangle_bytes())
}

/// Files kept in memory, with the list of what was read.
#[derive(Default)]
pub(crate) struct Files {
    pub(crate) files: BTreeMap<String, Vec<u8>>,
    pub(crate) reads: Vec<String>,
}

impl Files {
    pub(crate) fn with(mut self, name: &str, bytes: &[u8]) -> Self {
        self.files.insert(name.to_owned(), bytes.to_vec());
        self
    }
}

impl ImportContext for Files {
    fn read(&mut self, relative: &str) -> Result<Vec<u8>> {
        self.reads.push(relative.to_owned());
        self.files
            .get(relative)
            .cloned()
            .ok_or_else(|| atlas_core::err!(crate::errors::MISSING_DEPENDENCY, file = relative))
    }
}

/// Imports with default settings and limits and no files.
pub(crate) fn import(bytes: &[u8]) -> Result<ModelAsset> {
    import_with(
        &GltfImporter::default(),
        &mut Files::default(),
        bytes,
        &ImportSettings::default(),
    )
}

/// Imports with everything given.
pub(crate) fn import_with(
    importer: &GltfImporter,
    files: &mut Files,
    bytes: &[u8],
    settings: &ImportSettings,
) -> Result<ModelAsset> {
    match importer.import_with(files, bytes, settings)? {
        Imported::Model(model) => Ok(model),
        other => panic!("not a model: {other:?}"),
    }
}

/// The model of bytes that must import.
pub(crate) fn model(bytes: &[u8]) -> ModelAsset {
    import(bytes).unwrap()
}

/// The code of the error bytes must give.
pub(crate) fn code(bytes: &[u8]) -> String {
    import(bytes).unwrap_err().code().to_string()
}

/// The code of the error text must give, with the limits given.
pub(crate) fn code_with_limits(text: &str, limits: GltfLimits) -> (String, Vec<(String, String)>) {
    let error = import_with(
        &GltfImporter::with_limits(limits),
        &mut Files::default(),
        text.as_bytes(),
        &ImportSettings::default(),
    )
    .unwrap_err();
    (error.code().to_string(), error.to_diagnostic().args)
}

/// One channel of the rig's animation `Walk`, written as it is.
#[derive(Clone, Debug)]
pub(crate) struct RigTrack {
    pub(crate) node: usize,
    /// `translation`, `rotation`, `scale` or `weights`.
    pub(crate) path: &'static str,
    /// `STEP`, `LINEAR` or `CUBICSPLINE`.
    pub(crate) interpolation: &'static str,
    pub(crate) times: Vec<f32>,
    pub(crate) values: Vec<f32>,
}

/// A skinned test model. Nodes: 0 `Body` (mesh 0, skin 0), 1 `Hip` with child 2 `Knee`, whose
/// children are 3 to 6 (`J3` to `J6`). One non-indexed mesh `Body` of `positions` with the
/// `JOINTS_n` and `WEIGHTS_n` sets given, one skin `Armature` of `joint_nodes`, and an animation
/// `Walk` of `tracks` when there are any.
#[derive(Clone, Debug)]
pub(crate) struct Rig {
    pub(crate) positions: Vec<[f32; 3]>,
    pub(crate) joint_sets: Vec<Vec<[u16; 4]>>,
    /// Joints as unsigned bytes instead of unsigned shorts.
    pub(crate) byte_joints: bool,
    pub(crate) weight_sets: Vec<Vec<[f32; 4]>>,
    /// The `type` and `componentType` written for the weights (the bytes stay floats).
    pub(crate) weight_type: (&'static str, u32),
    pub(crate) joint_nodes: Vec<usize>,
    /// Column-major; none writes no `inverseBindMatrices`.
    pub(crate) inverse_binds: Vec<[f32; 16]>,
    pub(crate) tracks: Vec<RigTrack>,
}

/// A translation matrix, column-major.
pub(crate) fn translation(x: f32, y: f32, z: f32) -> [f32; 16] {
    [
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, x, y, z, 1.0,
    ]
}

impl Rig {
    /// Three vertices split between `Hip` and `Knee`, and one track of each interpolation.
    pub(crate) fn standard() -> Self {
        Self {
            positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            joint_sets: vec![vec![[0, 1, 0, 0], [1, 0, 0, 0], [0, 1, 0, 0]]],
            byte_joints: false,
            weight_sets: vec![vec![
                [0.75, 0.25, 0.0, 0.0],
                [1.0, 0.0, 0.0, 0.0],
                [0.5, 0.5, 0.0, 0.0],
            ]],
            weight_type: ("VEC4", 5126),
            joint_nodes: vec![1, 2],
            inverse_binds: vec![translation(0.0, -1.0, 0.0), translation(0.0, -1.5, 0.0)],
            tracks: vec![
                RigTrack {
                    node: 1,
                    path: "translation",
                    interpolation: "LINEAR",
                    times: vec![0.0, 0.5, 1.0],
                    values: vec![0.0, 1.0, 0.0, 0.0, 1.25, 0.0, 0.0, 1.0, 0.0],
                },
                RigTrack {
                    node: 2,
                    path: "rotation",
                    interpolation: "STEP",
                    times: vec![0.0, 0.75],
                    values: vec![0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.6, 0.8],
                },
                RigTrack {
                    node: 2,
                    path: "scale",
                    interpolation: "CUBICSPLINE",
                    times: vec![0.25, 1.5],
                    values: vec![
                        0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 0.5, 0.0, 0.0, //
                        0.0, 0.25, 0.0, 2.0, 2.0, 2.0, 0.0, 0.0, 0.0,
                    ],
                },
            ],
        }
    }

    /// The rig as a `.gltf` with its buffer embedded.
    pub(crate) fn gltf(&self) -> String {
        let (json, bin) = self.parts();
        let uri = format!("data:application/octet-stream;base64,{}", b64(&bin));
        json.replace(
            "\"byteLength\":0}",
            &format!("\"byteLength\":{},\"uri\":\"{uri}\"}}", bin.len()),
        )
    }

    /// The rig as a `.glb`.
    pub(crate) fn glb(&self) -> Vec<u8> {
        let (json, bin) = self.parts();
        glb(
            &json.replace(
                "\"byteLength\":0}",
                &format!("\"byteLength\":{}}}", bin.len()),
            ),
            &bin,
        )
    }

    fn parts(&self) -> (String, Vec<u8>) {
        let mut data = Data::default();
        let floats = |rows: &mut dyn Iterator<Item = f32>| -> Vec<u8> {
            rows.flat_map(f32::to_le_bytes).collect()
        };
        let position = data.add(
            "VEC3",
            5126,
            self.positions.len(),
            &floats(&mut self.positions.iter().flatten().copied()),
        );
        let mut attributes = format!("\"POSITION\":{position}");
        for (n, set) in self.joint_sets.iter().enumerate() {
            let bytes: Vec<u8> = if self.byte_joints {
                set.iter()
                    .flatten()
                    .map(|j| u8::try_from(*j).unwrap())
                    .collect()
            } else {
                set.iter().flatten().flat_map(|j| j.to_le_bytes()).collect()
            };
            let code = if self.byte_joints { 5121 } else { 5123 };
            let at = data.add("VEC4", code, set.len(), &bytes);
            write!(attributes, ",\"JOINTS_{n}\":{at}").unwrap();
        }
        for (n, set) in self.weight_sets.iter().enumerate() {
            let (kind, code) = self.weight_type;
            let at = data.add(
                kind,
                code,
                set.len(),
                &floats(&mut set.iter().flatten().copied()),
            );
            write!(attributes, ",\"WEIGHTS_{n}\":{at}").unwrap();
        }
        let mut skin = format!("\"name\":\"Armature\",\"joints\":{:?}", self.joint_nodes);
        if !self.inverse_binds.is_empty() {
            let at = data.add(
                "MAT4",
                5126,
                self.inverse_binds.len(),
                &floats(&mut self.inverse_binds.iter().flatten().copied()),
            );
            write!(skin, ",\"inverseBindMatrices\":{at}").unwrap();
        }
        let (mut samplers, mut channels) = (Vec::new(), Vec::new());
        for (s, track) in self.tracks.iter().enumerate() {
            let input = data.add(
                "SCALAR",
                5126,
                track.times.len(),
                &floats(&mut track.times.iter().copied()),
            );
            let width = match track.path {
                "rotation" => 4,
                "weights" => 1,
                _ => 3,
            };
            let output = data.add(
                ["", "SCALAR", "", "VEC3", "VEC4"][width],
                5126,
                track.values.len() / width,
                &floats(&mut track.values.iter().copied()),
            );
            samplers.push(format!(
                "{{\"input\":{input},\"output\":{output},\"interpolation\":\"{}\"}}",
                track.interpolation
            ));
            channels.push(format!(
                "{{\"sampler\":{s},\"target\":{{\"node\":{},\"path\":\"{}\"}}}}",
                track.node, track.path
            ));
        }
        let animations = if self.tracks.is_empty() {
            String::new()
        } else {
            format!(
                ",\"animations\":[{{\"name\":\"Walk\",\"samplers\":[{}],\"channels\":[{}]}}]",
                samplers.join(","),
                channels.join(",")
            )
        };
        let json = format!(
            "{{\"asset\":{{\"version\":\"2.0\"}},\"scene\":0,\"scenes\":[{{\"nodes\":[0,1]}}],\
\"nodes\":[{{\"name\":\"Body\",\"mesh\":0,\"skin\":0}},{{\"name\":\"Hip\",\"children\":[2],\"translation\":[0,1,0]}},\
{{\"name\":\"Knee\",\"children\":[3,4,5,6],\"translation\":[0,0.5,0],\"rotation\":[0,0,0.6,0.8]}},\
{{\"name\":\"J3\"}},{{\"name\":\"J4\"}},{{\"name\":\"J5\"}},{{\"name\":\"J6\"}}],\
\"meshes\":[{{\"name\":\"Body\",\"primitives\":[{{\"attributes\":{{{attributes}}}}}]}}],\
\"skins\":[{{{skin}}}]{animations},\
\"accessors\":[{}],\"bufferViews\":[{}],\"buffers\":[{{\"byteLength\":0}}]}}",
            data.accessors.join(","),
            data.views.join(",")
        );
        (json, data.bin)
    }
}

/// The mannequin's joints: name, parent (an index into this table) and rest translation from the
/// parent, in metres. Y is up, the figure faces +Z, so its left is +X; the feet stand on the
/// origin.
const MANNEQUIN_JOINTS: [(&str, Option<usize>, [f32; 3]); 11] = [
    ("Hips", None, [0.0, 0.95, 0.0]),
    ("Spine", Some(0), [0.0, 0.1, 0.0]),
    ("Head", Some(1), [0.0, 0.45, 0.0]),
    ("UpperArm.L", Some(1), [0.22, 0.4, 0.0]),
    ("LowerArm.L", Some(3), [0.0, -0.28, 0.0]),
    ("UpperArm.R", Some(1), [-0.22, 0.4, 0.0]),
    ("LowerArm.R", Some(5), [0.0, -0.28, 0.0]),
    ("UpperLeg.L", Some(0), [0.1, -0.05, 0.0]),
    ("LowerLeg.L", Some(7), [0.0, -0.45, 0.0]),
    ("UpperLeg.R", Some(0), [-0.1, -0.05, 0.0]),
    ("LowerLeg.R", Some(9), [0.0, -0.45, 0.0]),
]; // fixed: the shape of the sample mannequin

/// The mannequin's body: boxes in model space (joint, lowest corner, highest corner), each bound
/// wholly to its joint.
const MANNEQUIN_BOXES: [(usize, [f32; 3], [f32; 3]); 13] = [
    (0, [-0.15, 0.85, -0.1], [0.15, 1.05, 0.1]),
    (1, [-0.17, 1.05, -0.11], [0.17, 1.47, 0.11]),
    (2, [-0.09, 1.52, -0.1], [0.09, 1.76, 0.1]),
    (3, [0.18, 1.17, -0.05], [0.26, 1.47, 0.05]),
    (4, [0.185, 0.92, -0.045], [0.255, 1.17, 0.045]),
    (5, [-0.26, 1.17, -0.05], [-0.18, 1.47, 0.05]),
    (6, [-0.255, 0.92, -0.045], [-0.185, 1.17, 0.045]),
    (7, [0.03, 0.45, -0.07], [0.17, 0.92, 0.07]),
    (8, [0.04, 0.0, -0.06], [0.16, 0.45, 0.06]),
    (8, [0.04, 0.0, 0.06], [0.16, 0.07, 0.17]),
    (9, [-0.17, 0.45, -0.07], [-0.03, 0.92, 0.07]),
    (10, [-0.16, 0.0, -0.06], [-0.04, 0.45, 0.06]),
    (10, [-0.16, 0.0, 0.06], [-0.04, 0.07, 0.17]),
]; // fixed: the shape of the sample mannequin

/// The faces of a box: the outward normal and four corners in counter-clockwise order seen from
/// outside, a corner `i` taking the highest x when bit 0 is set, y for bit 1 and z for bit 2.
const BOX_FACES: [([f32; 3], [usize; 4]); 6] = [
    ([-1.0, 0.0, 0.0], [0, 4, 6, 2]),
    ([1.0, 0.0, 0.0], [1, 3, 7, 5]),
    ([0.0, -1.0, 0.0], [0, 1, 5, 4]),
    ([0.0, 1.0, 0.0], [2, 6, 7, 3]),
    ([0.0, 0.0, -1.0], [0, 2, 3, 1]),
    ([0.0, 0.0, 1.0], [4, 5, 7, 6]),
]; // fixed: the geometry of a box

/// The sine and cosine of half of each angle the clips use, in degrees (written out, so no
/// platform trigonometry decides the bytes).
const HALF_ANGLES: [(i32, f32, f32); 14] = [
    (0, 0.0, 1.0),
    (3, 0.026_176_9, 0.999_657_3),
    (4, 0.034_899_5, 0.999_390_8),
    (5, 0.043_619_4, 0.999_048_2),
    (8, 0.069_756_5, 0.997_564_1),
    (10, 0.087_155_7, 0.996_194_7),
    (15, 0.130_526_2, 0.991_444_9),
    (20, 0.173_648_2, 0.984_807_8),
    (25, 0.216_439_6, 0.976_296),
    (30, 0.258_819, 0.965_925_8),
    (35, 0.300_705_8, 0.953_717),
    (40, 0.342_020_1, 0.939_692_6),
    (45, 0.382_683_4, 0.923_879_5),
    (60, 0.5, 0.866_025_4),
]; // fixed: written-out half angles of the mannequin clips

/// A rotation of `degrees` about the axis `axis` (0 for x, 2 for z), as x, y, z, w.
fn turn(axis: usize, degrees: i32) -> [f32; 4] {
    let (_, sin, cos) = HALF_ANGLES
        .iter()
        .find(|(d, ..)| *d == degrees.abs())
        .copied()
        .unwrap_or_else(|| panic!("no half angle for {degrees} degrees"));
    let mut q = [0.0, 0.0, 0.0, cos];
    q[axis] = if degrees < 0 { -sin } else { sin };
    q
}

/// One track of a mannequin clip: a joint and its keys.
enum Keys {
    /// Rotations about one axis (0 for x, 2 for z), in degrees.
    Turn(usize, usize, &'static [i32]),
    /// Heights of the hips, in metres.
    Hips(&'static [f32]),
}

/// The mannequin's clips: name, key times and tracks. A positive turn about x swings a hanging
/// limb backwards (towards -Z) and bends the spine forwards; a positive turn about z lifts the
/// left arm outwards.
fn mannequin_clips() -> [(&'static str, &'static [f32], Vec<Keys>); 3] {
    use Keys::{Hips, Turn};
    [
        (
            "Idle",
            &[0.0, 1.0, 2.0],
            vec![
                Hips(&[0.95, 0.94, 0.95]),
                Turn(1, 0, &[0, 3, 0]),
                Turn(2, 0, &[0, -3, 0]),
                Turn(3, 2, &[4, 8, 4]),
                Turn(5, 2, &[-4, -8, -4]),
            ],
        ),
        (
            "Walk",
            &[0.0, 0.2, 0.4, 0.6, 0.8],
            vec![
                Hips(&[0.95, 0.98, 0.95, 0.98, 0.95]),
                Turn(1, 0, &[5, 3, 5, 3, 5]),
                Turn(7, 0, &[-25, 0, 25, 0, -25]),
                Turn(8, 0, &[5, 10, 15, 45, 5]),
                Turn(9, 0, &[25, 0, -25, 0, 25]),
                Turn(10, 0, &[15, 45, 5, 10, 15]),
                Turn(3, 0, &[20, 0, -20, 0, 20]),
                Turn(4, 0, &[-15, -10, -20, -10, -15]),
                Turn(5, 0, &[-20, 0, 20, 0, -20]),
                Turn(6, 0, &[-20, -10, -15, -10, -20]),
            ],
        ),
        (
            "Jump",
            &[0.0, 0.15, 0.3, 0.55, 0.8],
            vec![
                Hips(&[0.95, 0.82, 0.97, 0.93, 0.95]),
                Turn(1, 0, &[0, 20, -5, 10, 0]),
                Turn(7, 0, &[0, -40, 0, -35, 0]),
                Turn(8, 0, &[0, 60, 0, 45, 0]),
                Turn(9, 0, &[0, -40, 0, -35, 0]),
                Turn(10, 0, &[0, 60, 0, 45, 0]),
                Turn(3, 0, &[0, 30, -60, -30, 0]),
                Turn(5, 0, &[0, 30, -60, -30, 0]),
            ],
        ),
    ]
}

/// The mannequin of the sample `samples/third-person` (TP-2) as a `.glb`: thirteen boxes on a
/// skeleton of eleven joints, 1.76 m tall, with the clips `Idle`, `Walk` and `Jump`. Every
/// number is an `f32` written out or a sum of them, and the text has only integers and `f32`
/// values, so the bytes are the same on every target and in the `f32` and `f64` builds.
pub(crate) fn mannequin_glb() -> Vec<u8> {
    let mut data = Data::default();
    let primitive = mannequin_body(&mut data);
    let (nodes, binds) = mannequin_skeleton(&mut data);
    let animations = mannequin_animations(&mut data);
    let joint_nodes: Vec<usize> = (1..=MANNEQUIN_JOINTS.len()).collect();
    let json = format!(
        "{{\"asset\":{{\"version\":\"2.0\",\"generator\":\"Atlas test kit (TP-2)\"}},\
\"scene\":0,\"scenes\":[{{\"nodes\":[0,1]}}],\"nodes\":[{}],\
\"meshes\":[{{\"name\":\"Mannequin\",\"primitives\":[{primitive}]}}],\
\"materials\":[{{\"name\":\"Mannequin\",\"pbrMetallicRoughness\":{{\"baseColorFactor\":[0.8,0.8,0.8,1],\
\"metallicFactor\":0,\"roughnessFactor\":0.7}}}}],\
\"skins\":[{{\"name\":\"Armature\",\"skeleton\":1,\"joints\":{joint_nodes:?},\"inverseBindMatrices\":{binds}}}],\
\"animations\":[{}],\"accessors\":[{}],\"bufferViews\":[{}],\"buffers\":[{{\"byteLength\":{}}}]}}",
        nodes.join(","),
        animations.join(","),
        data.accessors.join(","),
        data.views.join(","),
        data.bin.len()
    );
    glb(&json, &data.bin)
}

/// Little-endian bytes of `values`.
fn le_floats(values: impl Iterator<Item = f32>) -> Vec<u8> {
    values.flat_map(f32::to_le_bytes).collect()
}

/// The mannequin's boxes in `data`, and the JSON of its one primitive.
fn mannequin_body(data: &mut Data) -> String {
    let (mut positions, mut normals, mut joints, mut indices) = (vec![], vec![], vec![], vec![]);
    for (joint, low, high) in MANNEQUIN_BOXES {
        for (normal, corners) in BOX_FACES {
            let first = u16::try_from(positions.len()).unwrap();
            for corner in corners {
                let pick = |axis: usize| {
                    if corner >> axis & 1 == 1 {
                        high[axis]
                    } else {
                        low[axis]
                    }
                };
                positions.push([pick(0), pick(1), pick(2)]);
                normals.push(normal);
                joints.push(u8::try_from(joint).unwrap());
            }
            indices.extend([0, 1, 2, 0, 2, 3].map(|k| first + k));
        }
    }
    let position = data.add(
        "VEC3",
        5126,
        positions.len(),
        &le_floats(positions.iter().flatten().copied()),
    );
    let (mut min, mut max) = ([f32::MAX; 3], [f32::MIN; 3]);
    for p in &positions {
        for axis in 0..3 {
            min[axis] = min[axis].min(p[axis]);
            max[axis] = max[axis].max(p[axis]);
        }
    }
    let bounds = format!(",\"min\":{},\"max\":{}}}", vector(&min), vector(&max));
    data.accessors[position] = data.accessors[position].replace('}', &bounds);
    let normal = data.add(
        "VEC3",
        5126,
        normals.len(),
        &le_floats(normals.iter().flatten().copied()),
    );
    let joint_bytes: Vec<u8> = joints.iter().flat_map(|j| [*j, 0, 0, 0]).collect();
    let joint = data.add("VEC4", 5121, joints.len(), &joint_bytes);
    let weight = data.add(
        "VEC4",
        5126,
        joints.len(),
        &le_floats(joints.iter().flat_map(|_| [1.0, 0.0, 0.0, 0.0])),
    );
    let index_bytes: Vec<u8> = indices.iter().flat_map(|i| i.to_le_bytes()).collect();
    let index = data.add("SCALAR", 5123, indices.len(), &index_bytes);
    format!(
        "{{\"attributes\":{{\"POSITION\":{position},\"NORMAL\":{normal},\"JOINTS_0\":{joint},\
\"WEIGHTS_0\":{weight}}},\"indices\":{index},\"material\":0}}"
    )
}

/// The mannequin's nodes (the mesh node, then the joints as nodes 1 to 11 in the table's order)
/// and the accessor of its inverse binds in `data`, which undo each joint's model-space rest
/// position.
fn mannequin_skeleton(data: &mut Data) -> (Vec<String>, usize) {
    let mut model_space: Vec<[f32; 3]> = Vec::new();
    let mut nodes = vec!["{\"name\":\"Mannequin\",\"mesh\":0,\"skin\":0}".to_owned()];
    for (at, (name, parent, local)) in MANNEQUIN_JOINTS.iter().enumerate() {
        let base = parent.map_or([0.0; 3], |p| model_space[p]);
        model_space.push([base[0] + local[0], base[1] + local[1], base[2] + local[2]]);
        let children: Vec<usize> = (0..MANNEQUIN_JOINTS.len())
            .filter(|c| MANNEQUIN_JOINTS[*c].1 == Some(at))
            .map(|c| c + 1)
            .collect();
        let children = if children.is_empty() {
            String::new()
        } else {
            format!(",\"children\":{children:?}")
        };
        nodes.push(format!(
            "{{\"name\":\"{name}\",\"translation\":{}{children}}}",
            vector(local)
        ));
    }
    let binds = data.add(
        "MAT4",
        5126,
        model_space.len(),
        &le_floats(
            model_space
                .iter()
                .flat_map(|p| translation(-p[0], -p[1], -p[2])),
        ),
    );
    (nodes, binds)
}

/// The mannequin's clips in `data`, as the JSON of each animation: one sampler per track,
/// linear keys.
fn mannequin_animations(data: &mut Data) -> Vec<String> {
    let mut animations = Vec::new();
    for (name, times, tracks) in mannequin_clips() {
        let input = data.add(
            "SCALAR",
            5126,
            times.len(),
            &le_floats(times.iter().copied()),
        );
        let (mut samplers, mut channels) = (Vec::new(), Vec::new());
        for (s, track) in tracks.iter().enumerate() {
            let (node, path, kind, values): (usize, &str, &str, Vec<f32>) = match track {
                Keys::Turn(joint, axis, degrees) => (
                    joint + 1,
                    "rotation",
                    "VEC4",
                    degrees.iter().flat_map(|d| turn(*axis, *d)).collect(),
                ),
                Keys::Hips(heights) => (
                    1,
                    "translation",
                    "VEC3",
                    heights.iter().flat_map(|y| [0.0, *y, 0.0]).collect(),
                ),
            };
            assert_eq!(values.len() % times.len(), 0, "{name}: one value per key");
            let output = data.add(kind, 5126, times.len(), &le_floats(values.iter().copied()));
            samplers.push(format!(
                "{{\"input\":{input},\"output\":{output},\"interpolation\":\"LINEAR\"}}"
            ));
            channels.push(format!(
                "{{\"sampler\":{s},\"target\":{{\"node\":{node},\"path\":\"{path}\"}}}}"
            ));
        }
        animations.push(format!(
            "{{\"name\":\"{name}\",\"samplers\":[{}],\"channels\":[{}]}}",
            samplers.join(","),
            channels.join(",")
        ));
    }
    animations
}

/// Three `f32` values as a JSON array (Rust's shortest round-trip text, the same everywhere).
fn vector(v: &[f32; 3]) -> String {
    format!("[{},{},{}]", v[0], v[1], v[2])
}

/// FNV-1a, 64 bits: the fingerprint the byte-stability tests pin.
pub(crate) fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x100_0000_01b3)
    })
}

/// The binary data of a test model: one view per accessor, each aligned to four bytes.
#[derive(Default)]
struct Data {
    bin: Vec<u8>,
    views: Vec<String>,
    accessors: Vec<String>,
}

impl Data {
    fn add(&mut self, kind: &str, component: u32, count: usize, bytes: &[u8]) -> usize {
        while !self.bin.len().is_multiple_of(4) {
            self.bin.push(0);
        }
        self.views.push(format!(
            "{{\"buffer\":0,\"byteOffset\":{},\"byteLength\":{}}}",
            self.bin.len(),
            bytes.len()
        ));
        self.bin.extend_from_slice(bytes);
        self.accessors.push(format!(
            "{{\"bufferView\":{},\"componentType\":{component},\"count\":{count},\"type\":\"{kind}\"}}",
            self.views.len() - 1
        ));
        self.accessors.len() - 1
    }
}
