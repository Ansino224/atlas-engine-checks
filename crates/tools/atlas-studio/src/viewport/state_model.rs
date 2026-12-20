//! The viewport model as the input of declaration roots: its cells, and what no interface shows.

use atlas_ui_host::{Input, Model};

use super::ViewState;

impl Model for ViewState {
    fn inputs(&self, each: &mut dyn FnMut(&dyn Input)) {
        let Self {
            draw,
            meshes,
            camera,
            nav,
            gizmo,
            strip,
            snap,
            hud,
            selected,
            primary,
            hovered,
            entered,
            pivot_edit,
            edge,
            environment,
            project_render,
            lights,
            // The 3D pass's own marks, and what finds the values above.
            files: _,
            loader: _,
            generation: _,
            framed: _,
            pivot_of: _,
            released: _,
            previewed: _,
        } = self;
        draw.inputs(each);
        let cells: [&dyn Input; 16] = [
            meshes,
            camera,
            nav,
            gizmo,
            strip,
            snap,
            hud,
            selected,
            primary,
            hovered,
            entered,
            pivot_edit,
            edge,
            environment,
            project_render,
            lights,
        ];
        for cell in cells {
            each(cell);
        }
    }
}
