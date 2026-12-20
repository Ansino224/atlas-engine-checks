//! The viewport's commands, as it contributes them: the tools, the frame of the selection, the
//! placement and view commands, the gizmo and the snap (reactions in [`super::panel`]).

use atlas_command::CommandSpec;

use super::environment::ENVIRONMENT_ADD;
use super::overlay as bar;
use super::panel::{BOX_SELECT, FRAME, GIZMO_SIZE, KEYBOARD, PIVOT_TOGGLE, SPACE_TOGGLE, TOOLS};
use super::pivot;
use super::snap::{SNAP_STEP, SNAP_TOGGLE};
use super::surface;
use crate::commands::spec;

/// Every command of the viewport.
pub(super) fn specs() -> Vec<CommandSpec> {
    let mut specs: Vec<CommandSpec> = TOOLS
        .iter()
        .map(|(id, _, chord, title)| {
            spec(id, "Show a transform gizmo of the selected entity")
                .title(title)
                .shortcut(chord)
                .category("view")
                .when("project.open")
        })
        .collect();
    specs.push(
        spec(
            FRAME,
            "Frame the selection, or everything with nothing selected",
        )
        .title("cmd.viewport.frame")
        .shortcut("F")
        .category("view")
        .when("project.open"),
    );
    specs.extend(surface::specs());
    specs.extend(bar::specs());
    specs.extend(pivot::specs());
    specs.push(
        spec(
            SPACE_TOGGLE,
            "Switch the gizmo between global and local axes",
        )
        .title("cmd.viewport.space.toggle")
        .shortcut("T")
        .category("view")
        .when("project.open"),
    );
    specs.push(
        spec(
            PIVOT_TOGGLE,
            "Switch the gizmo between the pivot and the centre of the selection",
        )
        .title("cmd.viewport.pivot.toggle")
        .category("view")
        .when("project.open"),
    );
    specs.push(
        spec(SNAP_TOGGLE, "Turn snapping of gizmo drags on or off")
            .title("cmd.viewport.snap.toggle")
            .shortcut("Y")
            .category("view")
            .when("project.open"),
    );
    specs.push(
        spec(
            SNAP_STEP,
            "Set a snap step: kind is move, rotate or scale; without value the next preset",
        )
        .title("cmd.viewport.snap.step")
        .category("view")
        .when("project.open"),
    );
    for (id, _, key, title) in KEYBOARD {
        let s = spec(
            id,
            "Transform the selection from the pointer without a handle; axis (x, y or z), \
             local and value apply an exact change at once",
        )
        .title(title)
        .category("view")
        .when("project.open");
        specs.push(match key {
            Some(k) => s.shortcut(k),
            None => s,
        });
    }
    specs.push(
        spec(
            ENVIRONMENT_ADD,
            "Write the preview look (sky, sun light, fog) into the scene as an entity",
        )
        .title("cmd.viewport.environment.add")
        .category("edit")
        .when("project.open"),
    );
    for (id, _, key, title) in GIZMO_SIZE {
        specs.push(
            spec(id, "Make the gizmo handles larger or smaller by one step")
                .title(title)
                .shortcut(key)
                .category("view")
                .when("project.open"),
        );
    }
    specs.push(
        spec(
            BOX_SELECT,
            "Select what a box covers: from and to are view pixels [x, y], mode is add or \
             remove (none replaces)",
        )
        .title("cmd.viewport.select.box")
        .category("edit")
        .when("project.open"),
    );
    specs
}
