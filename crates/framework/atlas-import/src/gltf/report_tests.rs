//! The import report (MC-1, [model content](../../../../../docs/design/studio/model-content.md)
//! section 5.1): every element of a glTF ends in an entry, the notes are its dropped rows, and
//! what was dropped silently before (shear, `extras`, tracks on nodes that are not joints, the
//! scenes not chosen) each has a dropped row with a cause and a code.

use std::cmp::Ordering;
use std::collections::BTreeSet;

use super::buffers::split;
use super::json::{parse, Json, JsonLimits};
use super::mannequin_tests::sample_file;
use super::testkit::{model, triangle_glb, triangle_gltf, with_top, Rig, RigTrack};
use super::{Cause, ElementKind, ModelAsset, Outcome, ReportEntry};

/// A JSON pointer token (`~` and `/` escaped), written here apart from the importer's.
fn token(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

/// The JSON of a `.gltf` or `.glb`.
fn json_of(bytes: &[u8]) -> Json {
    let container = split(bytes).unwrap();
    let limits = JsonLimits {
        depth: 64,
        values: 1 << 22,
    };
    parse(container.json, &limits).unwrap()
}

fn items<'a>(object: &'a Json, key: &str) -> &'a [Json] {
    object.get(key).and_then(Json::as_arr).unwrap_or(&[])
}

/// The walker of section 5.1: every element of every top-level array, every primitive,
/// attribute, morph target and channel, and every `extras` key and `extensions` name of each
/// of them, of the document and of `asset`.
fn elements(root: &Json) -> Vec<String> {
    let mut out = Vec::new();
    let mut objects: Vec<(String, &Json)> = vec![(String::new(), root)];
    if let Some(asset) = root.get("asset") {
        objects.push(("/asset".to_owned(), asset));
    }
    for (key, value) in root.as_obj().unwrap() {
        let Some(list) = value.as_arr() else {
            continue;
        };
        for (i, item) in list.iter().enumerate() {
            let at = format!("/{}/{i}", token(key));
            out.push(at.clone());
            objects.push((at.clone(), item));
            for (p, primitive) in items(item, "primitives").iter().enumerate() {
                let at = format!("{at}/primitives/{p}");
                out.push(at.clone());
                objects.push((at.clone(), primitive));
                for (name, _) in primitive
                    .get("attributes")
                    .and_then(Json::as_obj)
                    .unwrap_or(&[])
                {
                    out.push(format!("{at}/attributes/{}", token(name)));
                }
                for (t, _) in items(primitive, "targets").iter().enumerate() {
                    out.push(format!("{at}/targets/{t}"));
                }
            }
            for (c, channel) in items(item, "channels").iter().enumerate() {
                let at = format!("{at}/channels/{c}");
                out.push(at.clone());
                objects.push((at, channel));
            }
        }
    }
    for (at, object) in objects {
        match object.get("extras").map(|extras| extras.as_obj()) {
            Some(Some(keys)) if !keys.is_empty() => {
                for (key, _) in keys {
                    out.push(format!("{at}/extras/{}", token(key)));
                }
            }
            Some(_) => out.push(format!("{at}/extras")),
            None => {}
        }
        for (name, _) in object
            .get("extensions")
            .and_then(Json::as_obj)
            .unwrap_or(&[])
        {
            out.push(format!("{at}/extensions/{}", token(name)));
        }
    }
    out
}

/// Pointer order: numbers by value, names by text, a number before a name.
fn place(left: &str, right: &str) -> Ordering {
    let parts = |at: &str| -> Vec<(Option<usize>, String)> {
        at.split('/')
            .skip(1)
            .map(|part| (part.parse().ok(), part.to_owned()))
            .collect()
    };
    let (left, right) = (parts(left), parts(right));
    for (a, b) in left.iter().zip(&right) {
        let order = match (a.0, b.0) {
            (Some(x), Some(y)) => x.cmp(&y),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => a.1.cmp(&b.1),
        };
        if order != Ordering::Equal {
            return order;
        }
    }
    left.len().cmp(&right.len())
}

/// The triangle with custom properties, an unknown key, a sheared matrix, a second scene and
/// a node outside the chosen one, an unsupported extension and a supported one.
fn rich_gltf() -> String {
    let json = triangle_gltf()
        .replace(
            "\"nodes\":[{\"name\":\"Tri\",\"mesh\":0}]",
            "\"nodes\":[{\"name\":\"Tri\",\"mesh\":0,\"extras\":{\"spawn\":\"a\",\"hp/max\":3},\"pivot\":[0,0,0]},\
{\"name\":\"Sheared\",\"matrix\":[1,0,0,0,0.5,1,0,0,0,0,1,0,0,0,0,1]},{\"name\":\"Elsewhere\"}]",
        )
        .replace(
            "\"scenes\":[{\"nodes\":[0]}]",
            "\"scenes\":[{\"nodes\":[0,1]},{\"name\":\"Other\",\"nodes\":[2],\"extras\":7}]",
        )
        .replace(
            "\"doubleSided\":true}",
            "\"doubleSided\":true,\"extensions\":{\"KHR_materials_emissive_strength\":{\"emissiveStrength\":2}}}",
        );
    with_top(
        &json,
        "\"extensionsUsed\":[\"KHR_materials_emissive_strength\",\"KHR_lights_punctual\"],\
\"extensions\":{\"KHR_lights_punctual\":{\"lights\":[]}},\"extras\":{\"author\":\"x\"}",
    )
}

/// The standard rig with one more track, on the mesh node `Body`, which is not a joint.
fn rig_with_a_prop_track() -> Rig {
    let mut rig = Rig::standard();
    rig.tracks.push(RigTrack {
        node: 0,
        path: "translation",
        interpolation: "LINEAR",
        times: vec![0.0, 1.0],
        values: vec![0.0, 0.0, 0.0, 0.0, 1.0, 0.0],
    });
    rig
}

/// The triangle with what the importer has always left out with a note: a camera, an unbound
/// skin attribute, a morph target, a sparse accessor and an animation that moves nothing.
fn noted_gltf() -> String {
    let json = triangle_gltf()
        .replace("\"mesh\":0}]", "\"mesh\":0,\"camera\":0}]")
        .replace(
            "\"attributes\":{\"POSITION\":0}",
            "\"attributes\":{\"POSITION\":0,\"JOINTS_0\":0,\"TEXCOORD_5\":0},\"targets\":[{\"POSITION\":0}]",
        )
        .replace(
            "\"componentType\":5126,\"count\":3,\"type\":\"VEC3\"",
            "\"componentType\":5126,\"count\":3,\"type\":\"VEC3\",\"sparse\":{\"count\":1}",
        );
    with_top(
        &json,
        "\"animations\":[{\"channels\":[],\"samplers\":[]}],\"cameras\":[{\"type\":\"perspective\"}]",
    )
}

/// Every test model with its bytes.
fn models() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("triangle.gltf", triangle_gltf().into_bytes()),
        ("triangle.glb", triangle_glb()),
        ("rig.gltf", Rig::standard().gltf().into_bytes()),
        ("rig.glb", Rig::standard().glb()),
        ("prop track", rig_with_a_prop_track().gltf().into_bytes()),
        ("rich", rich_gltf().into_bytes()),
        ("noted", noted_gltf().into_bytes()),
        (
            "mannequin.glb",
            std::fs::read(sample_file("models/mannequin.glb")).unwrap(),
        ),
    ]
}

fn entries<'a>(model: &'a ModelAsset, at: &str) -> Vec<&'a ReportEntry> {
    model.report.entries.iter().filter(|e| e.at == at).collect()
}

/// The dropped entry at `at`: its cause and code.
fn dropped(model: &ModelAsset, at: &str) -> (Cause, String) {
    let found = entries(model, at);
    let row = found
        .iter()
        .find_map(|entry| match &entry.outcome {
            Outcome::Dropped { cause, code, .. } => Some((cause.clone(), code.to_string())),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no dropped entry at {at}: {found:?}"));
    row
}

#[test]
fn report_lists_every_element() {
    for (name, bytes) in models() {
        let model = model(&bytes);
        let listed: BTreeSet<&str> = model.report.entries.iter().map(|e| e.at.as_str()).collect();
        let walked = elements(&json_of(&bytes));
        assert!(walked.len() > 5, "{name}: the walker found {walked:?}");
        for at in &walked {
            assert!(listed.contains(at.as_str()), "{name}: no entry for {at}");
        }
    }
    // The importer knows every element of the models written as glTF 2.0 says.
    for (name, bytes) in models() {
        if name == "rich" {
            continue;
        }
        let model = model(&bytes);
        for entry in &model.report.entries {
            if let Outcome::Dropped { cause, .. } = &entry.outcome {
                assert_ne!(*cause, Cause::Unknown, "{name}: {entry:?}");
            }
        }
    }
}

#[test]
fn every_dropped_entry_has_a_cause_and_code() {
    let mut seen = 0;
    for (name, bytes) in models() {
        let model = model(&bytes);
        for entry in &model.report.entries {
            let Outcome::Dropped {
                cause,
                code,
                what,
                detail,
            } = &entry.outcome
            else {
                continue;
            };
            seen += 1;
            assert!(!what.is_empty(), "{name}: {entry:?}");
            let code = code.to_string();
            match cause {
                Cause::Unknown => assert_eq!(code, "ATL-IMPORT-0021", "{name}: {entry:?}"),
                Cause::Gap(id) => {
                    assert!(id.starts_with("L-"), "{name}: {entry:?}");
                    assert_eq!(code, "ATL-IMPORT-0015", "{name}: {entry:?}");
                }
                Cause::Decision(why) | Cause::Setting(why) => {
                    assert!(!why.is_empty(), "{name}: {entry:?}");
                    assert_eq!(code, "ATL-IMPORT-0015", "{name}: {entry:?}");
                }
            }
            if *cause != Cause::Unknown {
                assert!(!detail.is_empty(), "{name}: {entry:?}");
            }
        }
    }
    assert!(seen >= 15, "only {seen} dropped entries in the test models");
}

#[test]
fn notes_are_the_dropped_rows_of_the_report() {
    for (name, bytes) in models() {
        let model = model(&bytes);
        assert_eq!(model.notes, model.report.notes(), "{name}");
        let mut distinct = BTreeSet::new();
        for entry in &model.report.entries {
            if let Outcome::Dropped {
                code, what, detail, ..
            } = &entry.outcome
            {
                distinct.insert((code.to_string(), what.clone(), detail.clone()));
                let named = model
                    .notes
                    .iter()
                    .any(|note| note.code == *code && note.message.contains(what.as_str()));
                assert!(named, "{name}: no note for {entry:?} in {:?}", model.notes);
            }
        }
        assert_eq!(
            model.notes.len(),
            distinct.len(),
            "{name}: {:?}",
            model.notes
        );
    }
    // What the importer noted before the report is still noted, under the same code.
    let model = model(noted_gltf().as_bytes());
    let text: Vec<&str> = model.notes.iter().map(|n| n.message.as_str()).collect();
    for named in [
        "clip/0",
        "skin attributes of mesh/Tri",
        "cameras",
        "morph targets",
        "sparse accessors",
        "TEXCOORD_5",
    ] {
        assert!(text.iter().any(|t| t.contains(named)), "{named}: {text:?}");
    }
    for at in [
        "/cameras/0",
        "/accessors/0/sparse",
        "/meshes/0/primitives/0/targets/0",
        "/meshes/0/primitives/0/attributes/JOINTS_0",
        "/meshes/0/primitives/0/attributes/TEXCOORD_5",
        "/animations/0",
    ] {
        assert_eq!(dropped(&model, at).1, "ATL-IMPORT-0015", "{at}");
    }
}

#[test]
fn report_is_sorted_and_identical_across_runs() {
    for (name, bytes) in models() {
        let first = model(&bytes);
        let at: Vec<&str> = first.report.entries.iter().map(|e| e.at.as_str()).collect();
        for pair in at.windows(2) {
            assert_ne!(
                place(pair[0], pair[1]),
                Ordering::Greater,
                "{name}: {pair:?}"
            );
        }
        assert_eq!(first.report, model(&bytes).report, "{name}");
    }
    // Twelve nodes: `/nodes/10` comes after `/nodes/9`, not after `/nodes/1`.
    let mannequin = model(&std::fs::read(sample_file("models/mannequin.glb")).unwrap());
    let nodes: Vec<&str> = mannequin
        .report
        .entries
        .iter()
        .filter(|e| e.kind == ElementKind::Node)
        .map(|e| e.at.as_str())
        .collect();
    let expected: Vec<String> = (0..12).map(|n| format!("/nodes/{n}")).collect();
    assert_eq!(nodes, expected);
    // The order of keys in the file does not change the report.
    let one = rich_gltf();
    let two = one.replace("\"asset\":{\"version\":\"2.0\"},", "").replace(
        "\"scene\":0,",
        "\"scene\":0,\"asset\":{\"version\":\"2.0\"},",
    );
    assert_ne!(one, two);
    assert_eq!(model(one.as_bytes()).report, model(two.as_bytes()).report);
}

#[test]
fn unknown_key_is_reported_unknown() {
    let model = model(rich_gltf().as_bytes());
    assert_eq!(
        dropped(&model, "/nodes/0/pivot"),
        (Cause::Unknown, "ATL-IMPORT-0021".to_owned())
    );
    assert_eq!(entries(&model, "/nodes/0/pivot")[0].kind, ElementKind::Node);
    let unknown: Vec<_> = model
        .notes
        .iter()
        .filter(|n| n.code.to_string() == "ATL-IMPORT-0021")
        .collect();
    assert_eq!(unknown.len(), 1, "{:?}", model.notes);
    assert!(unknown[0].message.contains("/nodes/0/pivot"), "{unknown:?}");
    // An unknown top-level key and one in a primitive too.
    let more = with_top(&triangle_gltf(), "\"lods\":[1]")
        .replace("\"indices\":1,", "\"indices\":1,\"lod\":2,");
    let model = super::testkit::model(more.as_bytes());
    for at in ["/lods", "/meshes/0/primitives/0/lod"] {
        assert_eq!(dropped(&model, at).0, Cause::Unknown, "{at}");
    }
}

#[test]
fn shear_and_extras_and_node_tracks_are_reported() {
    let rich = model(rich_gltf().as_bytes());
    let gap = |id| (Cause::Gap(id), "ATL-IMPORT-0015".to_owned());
    let decision = |model: &ModelAsset, at| {
        let (cause, code) = dropped(model, at);
        assert!(matches!(cause, Cause::Decision(_)), "{at}: {cause:?}");
        assert_eq!(code, "ATL-IMPORT-0015");
    };
    // The shear of the matrix of node 1; the node itself is kept.
    assert_eq!(dropped(&rich, "/nodes/1/matrix"), gap("L-import-17"));
    assert!(entries(&rich, "/nodes/1")
        .iter()
        .all(|e| e.outcome == Outcome::Kept));
    // A matrix without shear (scaled and turned a quarter) has no such row.
    let square = triangle_gltf().replace(
        "{\"name\":\"Tri\",\"mesh\":0}",
        "{\"name\":\"Tri\",\"mesh\":0,\"matrix\":[0,2,0,0,-2,0,0,0,0,0,2,0,1,2,3,1]}",
    );
    let plain = model(square.as_bytes());
    assert_eq!(entries(&plain, "/nodes/0")[0].outcome, Outcome::Kept);
    assert!(plain
        .report
        .entries
        .iter()
        .all(|e| !matches!(e.outcome, Outcome::Dropped { .. })));
    // Custom properties, one row per key, on a node, a scene and the document.
    for at in [
        "/nodes/0/extras/spawn",
        "/nodes/0/extras/hp~1max",
        "/extras/author",
    ] {
        assert_eq!(dropped(&rich, at), gap("L-import-02"), "{at}");
        assert_eq!(entries(&rich, at)[0].kind, ElementKind::Extras);
    }
    assert_eq!(dropped(&rich, "/scenes/1/extras"), gap("L-import-02"));
    // The scene not chosen and the node only it shows.
    decision(&rich, "/scenes/1");
    decision(&rich, "/nodes/2");
    assert_eq!(entries(&rich, "/scenes/0")[0].outcome, Outcome::Kept);
    // Extensions: the supported one is kept where it is used, the other dropped everywhere.
    assert_eq!(
        entries(&rich, "/extensionsUsed/0")[0].outcome,
        Outcome::Kept
    );
    assert_eq!(
        entries(
            &rich,
            "/materials/0/extensions/KHR_materials_emissive_strength"
        )[0]
        .outcome,
        Outcome::Kept
    );
    for at in ["/extensionsUsed/1", "/extensions/KHR_lights_punctual"] {
        assert_eq!(dropped(&rich, at), gap("L-import-02"), "{at}");
    }
    // A track on a node that is not a joint is kept in the clip but does not move: dropped.
    let rig = model(rig_with_a_prop_track().gltf().as_bytes());
    assert_eq!(
        dropped(&rig, "/animations/0/channels/3"),
        gap("L-import-18")
    );
    for c in 0..3 {
        let at = format!("/animations/0/channels/{c}");
        let found = entries(&rig, &at);
        assert_eq!(found.len(), 1, "{at}: {found:?}");
        assert_eq!(found[0].outcome, Outcome::Kept, "{at}");
        assert_eq!(found[0].label.as_deref(), Some("clip/Walk"), "{at}");
    }
    let names: Vec<&str> = rig.notes.iter().map(|n| n.message.as_str()).collect();
    assert!(names.iter().any(|n| n.contains("not joints")), "{names:?}");
}

#[test]
fn products_are_labelled_and_generated_tangents_are_reported() {
    let model = model(triangle_gltf().as_bytes());
    let label = |at: &str| entries(&model, at)[0].label.clone();
    assert_eq!(label("/meshes/0").as_deref(), Some("mesh/Tri"));
    assert_eq!(label("/meshes/0/primitives/0").as_deref(), Some("mesh/Tri"));
    assert_eq!(label("/materials/0").as_deref(), Some("material/Paint"));
    let rig = super::testkit::model(Rig::standard().gltf().as_bytes());
    assert_eq!(
        entries(&rig, "/skins/0")[0].label.as_deref(),
        Some("skeleton/Armature")
    );
    assert_eq!(
        entries(&rig, "/meshes/0/primitives/0/attributes/WEIGHTS_0")[0].kind,
        ElementKind::JointSet
    );
    let quad = super::tangent_tests::quad(true);
    let generated = entries(&quad, "/meshes/0/primitives/0/attributes/TANGENT");
    assert!(
        matches!(
            generated[..],
            [ReportEntry {
                outcome: Outcome::Generated { .. },
                ..
            }]
        ),
        "{generated:?}"
    );
    let plain = super::tangent_tests::quad(false);
    assert!(entries(&plain, "/meshes/0/primitives/0/attributes/TANGENT").is_empty());
}

#[test]
fn dropped_primitives_and_unused_or_broken_images_are_reported() {
    // A primitive that is not a triangle list is dropped, and its attributes with it.
    let lines = triangle_gltf().replace("\"indices\":1,", "\"indices\":1,\"mode\":1,");
    let lines = model(lines.as_bytes());
    let (what, _) = match &entries(&lines, "/meshes/0/primitives/0")[0].outcome {
        Outcome::Dropped { what, detail, .. } => (what.clone(), detail.clone()),
        other => panic!("{other:?}"),
    };
    match &entries(&lines, "/meshes/0/primitives/0/attributes/POSITION")[0].outcome {
        Outcome::Dropped { what: same, .. } => assert_eq!(*same, what),
        other => panic!("{other:?}"),
    }
    // A texture and an image no material uses.
    let images =
        "\"textures\":[{\"source\":0}],\"images\":[{\"uri\":\"data:image/png;base64,AAAA\"}]";
    let unused = model(with_top(&triangle_gltf(), images).as_bytes());
    for at in ["/textures/0", "/images/0"] {
        let (cause, code) = dropped(&unused, at);
        assert_eq!(cause, Cause::Decision("model-content 1"), "{at}");
        assert_eq!(code, "ATL-IMPORT-0015");
    }
    // A used image that does not decode: the image and its texture, the partial import.
    let used = with_top(&triangle_gltf(), images).replace(
        "\"pbrMetallicRoughness\":{",
        "\"pbrMetallicRoughness\":{\"baseColorTexture\":{\"index\":0},",
    );
    let broken = model(used.as_bytes());
    for at in ["/textures/0", "/images/0"] {
        let (cause, _) = dropped(&broken, at);
        assert_eq!(cause, Cause::Decision("importers-and-processors 6"), "{at}");
    }
    assert_eq!(broken.notes.len(), 1, "{:?}", broken.notes);
}

#[test]
fn report_does_not_change_the_content_hash() {
    let plain = model(triangle_gltf().as_bytes());
    let noted = triangle_gltf().replace(
        "\"name\":\"Tri\",\"mesh\":0}",
        "\"name\":\"Tri\",\"mesh\":0,\"extras\":{\"a\":1},\"pivot\":2}",
    );
    let noted = model(noted.as_bytes());
    assert_ne!(plain.report, noted.report, "the reports differ");
    assert_eq!(plain.content_hash, noted.content_hash);
    assert_eq!(plain.meshes, noted.meshes);
    assert_eq!(plain.scene, noted.scene);
}
