//! The sample rows of the `SCENE` domain: the code, a one-line title and the program that
//! provokes it. One file per error domain, rows in code order, so packages adding codes of
//! different domains add rows in different files. The `sample!` macro is in `samples.rs`.

// Clippy accepts a wildcard of `super` when the crate is built for tests, so the expectation holds only otherwise.
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the rows name every program of the domain and a list of names would hide them"
    )
)]
use super::*;

pub(super) const ROWS: &[Sample] = &[
    sample!(
        "ATL-SCENE-0001",
        "Two entities that are each other's parent",
        scene_0001
    ),
    sample!(
        "ATL-SCENE-0002",
        "A prefab with a field nobody defined",
        scene_0002
    ),
    sample!(
        "ATL-SCENE-0003",
        "An instance of a prefab that is not in the library",
        scene_0003
    ),
    sample!(
        "ATL-SCENE-0004",
        "Two prefabs that contain each other",
        scene_0004
    ),
    sample!(
        "ATL-SCENE-0005",
        "Instances nested deeper than the limit allows",
        scene_0005
    ),
    sample!(
        "ATL-SCENE-0006",
        "An override of an entity the prefab does not have",
        scene_0006
    ),
    sample!(
        "ATL-SCENE-0007",
        "An override of a path the prefab locks",
        scene_0007
    ),
    sample!(
        "ATL-SCENE-0008",
        "A relation to an entity the prefab does not have",
        scene_0008
    ),
    sample!(
        "ATL-SCENE-0009",
        "An authored identifier equal to a derived one",
        scene_0009
    ),
    sample!(
        "ATL-SCENE-0010",
        "A mark on an entity the prefab does not contain",
        scene_0010
    ),
    sample!(
        "ATL-SCENE-0011",
        "An override that changes the identity of an entity",
        scene_0011
    ),
    sample!(
        "ATL-SCENE-0012",
        "A field that names no registered component",
        scene_0012
    ),
    sample!(
        "ATL-SCENE-0013",
        "A component written as something other than a struct",
        scene_0013
    ),
    sample!(
        "ATL-SCENE-0014",
        "A component field with the wrong kind of value",
        scene_0014
    ),
    sample!(
        "ATL-SCENE-0015",
        "A component without one of its required fields",
        scene_0015
    ),
    sample!(
        "ATL-SCENE-0016",
        "The same component name registered twice",
        scene_0016
    ),
    sample!("ATL-SCENE-0017", "An entity with two parents", scene_0017),
    sample!(
        "ATL-SCENE-0018",
        "A system that writes NaN into a local transform",
        scene_0018
    ),
    sample!("ATL-SCENE-0019", "A Folder given a translation", scene_0019),
    sample!(
        "ATL-SCENE-0020",
        "A pivot set on a plain entity",
        scene_0020
    ),
    sample!(
        "ATL-SCENE-0021",
        "An entity on a render layer the project does not name",
        scene_0021
    ),
    sample!(
        "ATL-SCENE-0022",
        "A layered camera that clears an unknown thing",
        scene_0022
    ),
    sample!(
        "ATL-SCENE-0023",
        "A map camera that sees the screen showing its own map",
        scene_0023
    ),
    sample!(
        "ATL-SCENE-0024",
        "A screen that shows a view texture no camera draws into",
        scene_0024
    ),
    sample!(
        "ATL-SCENE-0025",
        "A view texture five thousand pixels wide",
        scene_0025
    ),
    sample!(
        "ATL-SCENE-0026",
        "A spawn of a prefab the project does not have",
        scene_0026
    ),
    sample!(
        "ATL-SCENE-0027",
        "A loop that spawns more than a tick carries out",
        scene_0027
    ),
    sample!(
        "ATL-SCENE-0028",
        "A cooked scene whose copy stopped halfway",
        scene_0028
    ),
    sample!(
        "ATL-SCENE-0029",
        "A cooked scene beside a newer text of its scene",
        scene_0029
    ),
];
