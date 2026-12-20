//! The sample rows of the `PROJECT` domain: the code, a one-line title and the program that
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
        "ATL-PROJECT-0001",
        "A manifest with a key nobody declared",
        project_0001
    ),
    sample!(
        "ATL-PROJECT-0002",
        "An engine range whose lowest version is not below its highest",
        project_0002
    ),
    sample!(
        "ATL-PROJECT-0004",
        "A folder with no manifest",
        project_0004
    ),
    sample!(
        "ATL-PROJECT-0006",
        "Saving before a project is open",
        project_0006
    ),
    sample!(
        "ATL-PROJECT-0009",
        "A scene file changed by someone else after it was opened",
        project_0009
    ),
    sample!(
        "ATL-PROJECT-0010",
        "A scene command on a scene that is not open",
        project_0010
    ),
    sample!(
        "ATL-PROJECT-0011",
        "A scene path that leaves the project",
        project_0011
    ),
    sample!(
        "ATL-PROJECT-0012",
        "Reading an entity the scene does not have",
        project_0012
    ),
    sample!(
        "ATL-PROJECT-0013",
        "Moving an entity under its own child",
        project_0013
    ),
    sample!(
        "ATL-PROJECT-0014",
        "Creating an entity with an empty name",
        project_0014
    ),
    sample!(
        "ATL-PROJECT-0015",
        "Undoing a rename after someone else renamed the same entity",
        project_0015
    ),
    sample!(
        "ATL-PROJECT-0016",
        "Closing a scene that has unsaved changes",
        project_0016
    ),
    sample!(
        "ATL-PROJECT-0017",
        "Asking for changes since a revision the log no longer holds",
        project_0017
    ),
    sample!(
        "ATL-PROJECT-0018",
        "Renaming an entity that another actor has claimed",
        project_0018
    ),
    sample!(
        "ATL-PROJECT-0019",
        "Releasing a claim that is not yours",
        project_0019
    ),
    sample!(
        "ATL-PROJECT-0020",
        "Redoing when nothing was undone",
        project_0020
    ),
    sample!(
        "ATL-PROJECT-0021",
        "Adding a component type the project does not know",
        project_0021
    ),
    sample!(
        "ATL-PROJECT-0022",
        "A format limit of zero in the settings",
        project_0022
    ),
    sample!(
        "ATL-PROJECT-0023",
        "A profile budget of zero milliseconds in the settings",
        project_0023
    ),
    sample!(
        "ATL-PROJECT-0024",
        "An input map binding that is not one",
        project_0024
    ),
    sample!(
        "ATL-PROJECT-0025",
        "A physics backend the engine does not have in the settings",
        project_0025
    ),
    sample!(
        "ATL-PROJECT-0026",
        "A script listed outside the project folder",
        project_0026
    ),
    sample!(
        "ATL-PROJECT-0027",
        "A project that keeps no crash reports",
        project_0027
    ),
    sample!(
        "ATL-PROJECT-0028",
        "A project that asks for three samples per pixel",
        project_0028
    ),
    sample!(
        "ATL-PROJECT-0029",
        "An MCP grants file that names a tier that does not exist",
        project_0029
    ),
    sample!(
        "ATL-PROJECT-0030",
        "A feedback repository that is not owner/name",
        project_0030
    ),
    sample!(
        "ATL-PROJECT-0031",
        "An export preset whose target does not exist",
        project_0031
    ),
    sample!(
        "ATL-PROJECT-0032",
        "atlas export --preset with a name the project lacks",
        project_0032
    ),
    sample!(
        "ATL-PROJECT-0033",
        "Pasting a text that holds no copied entities",
        project_0033
    ),
    sample!(
        "ATL-PROJECT-0034",
        "A preload list that is one path",
        project_0034
    ),
];
