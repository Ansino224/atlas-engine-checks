//! Keep-world reparent and the grouping rules of the scene writes (GR-2): a reparent keeps the
//! world place by default, `keep: "local"` keeps the old meaning, a shear is refused; a Folder
//! cannot be moved and a Group's primary part names a descendant, whatever command writes them.

use atlas_reflect::Value;
use atlas_scene::{Folder, Group};

use crate::scene_group_tests::{
    assert_close, floats, id_of, ids, parent_of, row_field, worlds, BOXES,
};
use atlas_math::Real;

use crate::scene_rig::{code, obj, text, Rig};

#[test]
fn reparent_keeps_world_by_default() {
    let mut rig = Rig::with_scene(BOXES);
    let before = worlds(&rig.scene_text());
    // The lamp leaves the turned floor for the root.
    rig.run("scene.entity.reparent", &[("id", text("ent_lampx"))])
        .unwrap();
    assert_eq!(parent_of(&rig, "ent_lampx"), None);
    let after = worlds(&rig.scene_text());
    assert_close(&before["ent_lampx"], &after["ent_lampx"], 1e-12, "lamp");
    // A box 10 km out goes under the turned floor.
    rig.run(
        "scene.entity.reparent",
        &[("id", text("ent_cubea")), ("parent", text("ent_floor1"))],
    )
    .unwrap();
    let under = worlds(&rig.scene_text());
    assert_close(&before["ent_cubea"], &under["ent_cubea"], 1e-12, "box");
    // Between parents that differ only by a translation, rotation and scale keep their text.
    let kept = row_field(&rig, "ent_cubeb", "transform").unwrap();
    rig.run(
        "scene.entity.create",
        &[
            ("name", text("Shelf")),
            ("id", text("ent_shelf")),
            (
                "fields",
                obj(&[(
                    "transform",
                    obj(&[("position", floats(&[0.5, 0.25, 0.125]))]),
                )]),
            ),
        ],
    )
    .unwrap();
    rig.run(
        "scene.entity.reparent",
        &[("id", text("ent_cubeb")), ("parent", text("ent_shelf"))],
    )
    .unwrap();
    let new = row_field(&rig, "ent_cubeb", "transform").unwrap();
    assert_eq!(new.field("rotation"), kept.field("rotation"));
    assert_eq!(new.field("scale"), kept.field("scale"));
    let shelved = worlds(&rig.scene_text());
    assert_close(
        &before["ent_cubeb"],
        &shelved["ent_cubeb"],
        1e-15,
        "shelved",
    );
}

#[test]
fn reparent_keep_local_keeps_the_old_meaning() {
    let mut rig = Rig::with_scene(BOXES);
    let kept = row_field(&rig, "ent_lampx", "transform");
    rig.run(
        "scene.entity.reparent",
        &[("id", text("ent_lampx")), ("keep", text("local"))],
    )
    .unwrap();
    assert_eq!(parent_of(&rig, "ent_lampx"), None);
    assert_eq!(row_field(&rig, "ent_lampx", "transform"), kept);
    let after = worlds(&rig.scene_text());
    assert_eq!(after["ent_lampx"].to_cols_array()[12..15], [1.0, 2.0, 3.0]);
    let other = rig.run(
        "scene.entity.reparent",
        &[("id", text("ent_lampx")), ("keep", text("both"))],
    );
    assert_eq!(code(&other), "ATL-PROJECT-0014");
}

#[test]
fn reparent_refuses_a_shear_with_a_coded_error() {
    let mut rig = Rig::with_scene(BOXES);
    let before = rig.scene_text();
    // A turned box under a parent stretched along X: its world place needs a shear.
    let sheared = rig.run(
        "scene.entity.reparent",
        &[("id", text("ent_cubea")), ("parent", text("ent_stretch"))],
    );
    assert_eq!(code(&sheared), "ATL-PROJECT-0041");
    assert_eq!(rig.scene_text(), before, "nothing changed");
    // Keeping the local transform is always possible.
    rig.run(
        "scene.entity.reparent",
        &[
            ("id", text("ent_cubea")),
            ("parent", text("ent_stretch")),
            ("keep", text("local")),
        ],
    )
    .unwrap();
    // An unturned box under the stretched parent is only scaled: allowed, and it stays put.
    let before = worlds(&rig.scene_text());
    rig.run(
        "scene.entity.reparent",
        &[("id", text("ent_cubec")), ("parent", text("ent_stretch"))],
    )
    .unwrap();
    let after = worlds(&rig.scene_text());
    assert_close(
        &before["ent_cubec"],
        &after["ent_cubec"],
        1e-12,
        "scaled box",
    );
}

#[test]
fn a_group_under_a_turned_parent_has_its_pivot_at_its_parts() {
    let mut rig = Rig::with_scene(BOXES);
    let before = worlds(&rig.scene_text());
    let group = id_of(
        &rig.run("scene.group.create", &[("ids", ids(&["ent_lampx"]))])
            .unwrap(),
    );
    let after = worlds(&rig.scene_text());
    // One part: the bottom centre of its place is the place itself.
    let (lamp, pivot) = (
        before["ent_lampx"].to_cols_array(),
        after[&group].to_cols_array(),
    );
    for row in 12..15 {
        assert!(
            (lamp[row] - pivot[row]).abs() <= 1e-12,
            "{row}: {}",
            pivot[row]
        );
    }
    assert_close(&before["ent_lampx"], &after["ent_lampx"], 1e-12, "lamp");
    // A parent named with the ids must be theirs.
    let other = rig.run(
        "scene.group.create",
        &[("ids", ids(&["ent_cubea"])), ("parent", text("ent_floor1"))],
    );
    assert_eq!(code(&other), "ATL-PROJECT-0014");
    rig.run(
        "scene.group.create",
        &[("ids", ids(&[&group])), ("parent", text("ent_floor1"))],
    )
    .unwrap();
}

/// A Group with a parent, a sibling between it and its parts in the file, and relations of
/// another kind to and from it.
const CRATE: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_floor1\", name: \"Floor\", transform: { position: [5.0, 0.0, 0.0] } },
    { id: \"ent_crate\", name: \"Crate\", transform: { position: [1.0, 0.0, 0.0] }, Group: {} },
    { id: \"ent_other\", name: \"Other\" },
    { id: \"ent_parta\", name: \"A\", transform: { position: [0.5, 1.0, 0.0] } },
    { id: \"ent_partb\", name: \"B\", transform: { position: [-0.5, 1.0, 0.0] } },
  ],
  relations: [
    { kind: \"parent\", from: \"ent_crate\", to: \"ent_floor1\" },
    { kind: \"parent\", from: \"ent_other\", to: \"ent_floor1\" },
    { kind: \"parent\", from: \"ent_parta\", to: \"ent_crate\" },
    { kind: \"parent\", from: \"ent_partb\", to: \"ent_crate\" },
    { kind: \"link\", from: \"ent_other\", to: \"ent_crate\" },
    { kind: \"link\", from: \"ent_crate\", to: \"ent_parta\" },
    { kind: \"link\", from: \"ent_other\", to: \"ent_floor1\" },
  ],
}
";

#[test]
fn ungroup_takes_the_group_place_and_every_relation_of_the_group() {
    let mut rig = Rig::with_scene(CRATE);
    let before = worlds(&rig.scene_text());
    rig.run("scene.group.ungroup", &[("id", text("ent_crate"))])
        .unwrap();
    let after = worlds(&rig.scene_text());
    for part in ["ent_parta", "ent_partb"] {
        assert_eq!(
            parent_of(&rig, part).as_deref(),
            Some("ent_floor1"),
            "{part}"
        );
        assert_close(&before[part], &after[part], 1e-15, part);
    }
    let doc = rig.session().scene(crate::scene_rig::SCENE_PATH).unwrap();
    let under: Vec<&str> = doc
        .entities()
        .iter()
        .filter(|e| e.parent.as_deref() == Some("ent_floor1"))
        .map(|e| e.id.as_str())
        .collect();
    assert_eq!(
        under,
        ["ent_parta", "ent_partb", "ent_other"],
        "the group's place"
    );
    let relations: Vec<(&str, &str, &str)> = doc
        .index
        .relations
        .iter()
        .map(|r| (r.kind.as_str(), r.from.as_str(), r.to.as_str()))
        .collect();
    assert_eq!(
        relations,
        [
            ("parent", "ent_other", "ent_floor1"),
            ("parent", "ent_parta", "ent_floor1"),
            ("parent", "ent_partb", "ent_floor1"),
            ("link", "ent_other", "ent_floor1"),
        ]
    );
}

#[test]
fn a_damaged_transform_is_refused_by_the_grouping_commands() {
    for (bad, why) in [
        ("rotation: [0.0, 0.0, 0.0, 0.0]", "a zero rotation"),
        (
            "rotation: [1e308, 1e308, 0.0, 0.0]",
            "a rotation too long to measure",
        ),
        ("rotation: [0.0, 0.0, 1.0]", "three numbers for a rotation"),
        ("position: [1.0, \"x\", 0.0]", "text for a number"),
        ("scale: [1.0, 0.0, 1.0]", "a zero scale"),
        ("skew: [1.0, 0.0, 0.0]", "an unknown part"),
    ] {
        let scene = CRATE.replace(
            "transform: { position: [0.5, 1.0, 0.0] }",
            &format!("transform: {{ {bad} }}"),
        );
        let mut rig = Rig::with_scene(&scene);
        let moved = rig.run(
            "scene.entity.reparent",
            &[("id", text("ent_parta")), ("keep", text("world"))],
        );
        assert_eq!(code(&moved), "ATL-PROJECT-0014", "{why}");
    }
}

#[test]
fn split_refuses_a_shear_at_any_size_and_a_flat_matrix() {
    use crate::scene_place::split;
    use atlas_math::{Mat4, Quat, Vec3, Vec4};
    // A turned and scaled matrix splits back.
    let fine = Mat4::from_scale_rotation_translation(
        Vec3::new(2000.0, 0.5, 3.0),
        Quat::from_rotation_y(0.7),
        Vec3::new(1.0, 2.0, 3.0),
    );
    assert!(split(&fine, "ent_a", "ent_b").is_ok());
    // A shear of 1e-4 relative to a size of 1e-3 is refused, as at any other size.
    for size in [1e-3, 1.0, 1e3] {
        let sheared = Mat4::from_cols(
            Vec4::new(size, 0.0, 0.0, 0.0),
            Vec4::new(size * 1e-4, size, 0.0, 0.0),
            Vec4::new(0.0, 0.0, size, 0.0),
            Vec4::W,
        );
        assert!(split(&sheared, "ent_a", "ent_b").is_err(), "size {size}");
    }
    // A flat matrix (one axis of zero length) and one with an infinity are refused.
    let flat = Mat4::from_cols(Vec4::ZERO, Vec4::Y, Vec4::Z, Vec4::W);
    let infinite = Mat4::from_cols(
        Vec4::new(Real::INFINITY, 0.0, 0.0, 0.0),
        Vec4::Y,
        Vec4::Z,
        Vec4::W,
    );
    for m in [flat, infinite, Mat4::ZERO] {
        assert_eq!(
            split(&m, "ent_a", "ent_b")
                .err()
                .map(|e| e.code().to_string()),
            Some("ATL-PROJECT-0041".to_owned())
        );
    }
}

/// The scene of [`BOXES`] with a Folder that holds the lamp, its transform written as the
/// identity, and the grouping types known to the host.
fn folder_rig() -> Rig {
    let scene = BOXES.replace(
        "    { id: \"ent_stretch\"",
        "    { id: \"ent_shelf\", name: \"Shelf\", transform: { position: [0.0, 0.0, 0.0] }, Folder: {} },\n    { id: \"ent_stretch\"",
    );
    let mut rig = Rig::with_scene(&scene);
    rig.host.components.register::<Folder>().register::<Group>();
    rig
}

#[test]
fn a_folder_cannot_be_moved_by_any_write() {
    let mut rig = folder_rig();
    let before = rig.scene_text();
    let set = rig.run(
        "scene.entity.set",
        &[
            ("id", text("ent_shelf")),
            ("path", text("transform.position")),
            ("value", floats(&[1.0, 0.0, 0.0])),
        ],
    );
    assert_eq!(code(&set), "ATL-PROJECT-0043");
    assert!(message(&set).contains("a translation"), "{}", message(&set));
    let whole = rig.run(
        "scene.entity.set",
        &[
            ("id", text("ent_shelf")),
            ("path", text("transform")),
            ("value", obj(&[("scale", floats(&[2.0, 2.0, 2.0]))])),
        ],
    );
    assert_eq!(code(&whole), "ATL-PROJECT-0043");
    assert!(message(&whole).contains("a scale"), "{}", message(&whole));
    let many = rig.run(
        "scene.entity.set_many",
        &[(
            "sets",
            Value::List(vec![obj(&[
                ("id", text("ent_shelf")),
                ("path", text("transform.rotation")),
                ("value", floats(&[0.0, 1.0, 0.0, 0.0])),
            ])]),
        )],
    );
    assert_eq!(code(&many), "ATL-PROJECT-0043");
    assert!(message(&many).contains("a rotation"), "{}", message(&many));
    let added = rig.run(
        "scene.component.add",
        &[("id", text("ent_cubea")), ("component", text("Folder"))],
    );
    assert_eq!(
        code(&added),
        "ATL-PROJECT-0043",
        "a moved entity cannot become a folder"
    );
    let created = rig.run(
        "scene.entity.create",
        &[
            ("name", text("Bin")),
            (
                "fields",
                obj(&[
                    ("Folder", obj(&[])),
                    ("transform", obj(&[("position", floats(&[0.0, 1.0, 0.0]))])),
                ]),
            ),
        ],
    );
    assert_eq!(code(&created), "ATL-PROJECT-0043");
    assert_eq!(rig.scene_text(), before, "nothing changed");
    // The identity is still allowed, and an unmoved entity can become a folder.
    rig.run(
        "scene.entity.set",
        &[
            ("id", text("ent_shelf")),
            ("path", text("transform.position")),
            ("value", floats(&[0.0, 0.0, 0.0])),
        ],
    )
    .unwrap();
    let bare = rig
        .run("scene.entity.create", &[("name", text("Bare"))])
        .unwrap();
    rig.run(
        "scene.component.add",
        &[("id", text(&id_of(&bare))), ("component", text("Folder"))],
    )
    .unwrap();
    // A group is not a folder: it is created where it is written.
    rig.run(
        "scene.entity.create",
        &[
            ("name", text("Crate")),
            (
                "fields",
                obj(&[
                    ("Group", obj(&[])),
                    ("transform", obj(&[("position", floats(&[0.0, 1.0, 0.0]))])),
                ]),
            ),
        ],
    )
    .unwrap();
}

fn message<T>(result: &atlas_core::Result<T>) -> String {
    result
        .as_ref()
        .err()
        .map(ToString::to_string)
        .unwrap_or_default()
}

#[test]
fn a_group_primary_must_name_a_descendant() {
    let mut rig = folder_rig();
    let group = id_of(
        &rig.run(
            "scene.group.create",
            &[("ids", ids(&["ent_cubea", "ent_cubeb"]))],
        )
        .unwrap(),
    );
    let set = |rig: &mut Rig, value: &str| {
        rig.run(
            "scene.entity.set",
            &[
                ("id", text(&group)),
                ("path", text("Group.primary")),
                ("value", text(value)),
            ],
        )
    };
    set(&mut rig, "ent_cubea").unwrap();
    assert_eq!(
        row_field(&rig, &group, "Group"),
        Some(obj(&[("primary", text("ent_cubea"))]))
    );
    set(&mut rig, "").unwrap();
    assert_eq!(code(&set(&mut rig, "ent_lampx")), "ATL-PROJECT-0042");
    assert_eq!(
        code(&set(&mut rig, &group)),
        "ATL-PROJECT-0042",
        "not itself"
    );
    let component = rig.run(
        "scene.component.set",
        &[
            ("id", text(&group)),
            ("component", text("Group")),
            ("field", text("primary")),
            ("value", text("ent_floor1")),
        ],
    );
    assert_eq!(code(&component), "ATL-PROJECT-0042");
    let added = rig.run(
        "scene.component.add",
        &[
            ("id", text("ent_floor1")),
            ("component", text("Group")),
            ("value", obj(&[("primary", text("ent_cubec"))])),
        ],
    );
    assert_eq!(code(&added), "ATL-PROJECT-0042");
    rig.run(
        "scene.component.add",
        &[
            ("id", text("ent_floor1")),
            ("component", text("Group")),
            ("value", obj(&[("primary", text("ent_lampx"))])),
        ],
    )
    .unwrap();
    // A primary moved out by a reparent is reported by project.check, not refused, and the
    // group can still be moved.
    rig.run(
        "scene.entity.reparent",
        &[("id", text("ent_lampx")), ("keep", text("local"))],
    )
    .unwrap();
    rig.run(
        "scene.entity.set",
        &[
            ("id", text("ent_floor1")),
            ("path", text("transform.position")),
            ("value", floats(&[6.0, 0.0, 0.0])),
        ],
    )
    .unwrap();
}
