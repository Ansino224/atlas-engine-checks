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
    sample!(
        "ATL-PROJECT-0035",
        "Opening a scene file that is not in the project",
        project_0035
    ),
    sample!(
        "ATL-PROJECT-0037",
        "A pack include glob that leaves the project",
        project_0037
    ),
    sample!(
        "ATL-PROJECT-0038",
        "Grouping a child of one entity with a root",
        project_0038
    ),
    sample!(
        "ATL-PROJECT-0039",
        "Ungrouping an entity that is neither a Group nor a Folder",
        project_0039
    ),
    sample!(
        "ATL-PROJECT-0040",
        "Setting the pivot of an entity that is not a Group",
        project_0040
    ),
    sample!(
        "ATL-PROJECT-0041",
        "Moving a turned box under a stretched parent, keeping its world place",
        project_0041
    ),
    sample!(
        "ATL-PROJECT-0042",
        "A group primary part that is not under the group",
        project_0042
    ),
    sample!(
        "ATL-PROJECT-0043",
        "Giving a Folder a position",
        project_0043
    ),
    sample!(
        "ATL-PROJECT-0044",
        "Moving an entity to an index past the end of its new siblings",
        project_0044
    ),
    sample!(
        "ATL-PROJECT-0045",
        "Two root folders that both place the lights",
        project_0045
    ),
    sample!(
        "ATL-PROJECT-0046",
        "Setting a key of the Studio in the project",
        project_0046
    ),
    sample!(
        "ATL-PROJECT-0047",
        "Setting a key no run of a project can obey",
        project_0047
    ),
    sample!(
        "ATL-PROJECT-0048",
        "A project with a rate of zero ticks a second",
        project_0048
    ),
    sample!(
        "ATL-PROJECT-0049",
        "Turning the project's log off",
        project_0049
    ),
    sample!(
        "ATL-PROJECT-0050",
        "Muting a code no loaded part of the engine defines",
        project_0050
    ),
    sample!(
        "ATL-PROJECT-0051",
        "A widest picture narrower than the narrowest one",
        project_0051
    ),
    sample!(
        "ATL-PROJECT-0052",
        "Exporting a preset for 32-bit Windows, which the engine no longer builds",
        project_0052
    ),
    sample!(
        "ATL-PROJECT-0053",
        "A game that keeps a setting nobody playing can change",
        project_0053
    ),
    sample!(
        "ATL-PROJECT-0054",
        "A save kind that does not say what a load does",
        project_0054
    ),
    sample!(
        "ATL-PROJECT-0055",
        "Exporting a project that has no id",
        project_0055
    ),
    sample!(
        "ATL-PROJECT-0056",
        "One script in two languages, left over from a change",
        project_0056
    ),
    sample!(
        "ATL-PROJECT-0057",
        "Two scripts of one name, one of them a behaviour",
        project_0057
    ),
    sample!(
        "ATL-PROJECT-0058",
        "A behaviour named like a component of the engine",
        project_0058
    ),
    sample!(
        "ATL-PROJECT-0059",
        "A behaviour whose file name is no name",
        project_0059
    ),
    sample!(
        "ATL-PROJECT-0060",
        "A text for a field of a script that is a number",
        project_0060
    ),
    sample!(
        "ATL-PROJECT-0061",
        "An entity without a component that its script uses",
        project_0061
    ),
    sample!(
        "ATL-PROJECT-0064",
        "A script asks for a scene the game does not have",
        project_0064
    ),
    sample!(
        "ATL-PROJECT-0065",
        "The next scene of a game is damaged",
        project_0065
    ),
];
