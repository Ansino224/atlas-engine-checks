//! The viewport model as the input of declaration roots: its cells, and what no interface shows;
//! and the part of the camera that the view's bar and menus show, in a cell of its own, so a move
//! of the camera declares none of them.

use atlas_ui_host::{Input, Model};

use super::ViewState;
use crate::viewport::camera::{Projection, ShadingMode, ViewportCamera};

/// How the view draws, whatever its camera looks at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewLook {
    /// Perspective or orthographic.
    pub projection: Projection,
    /// Lit or unlit.
    pub shading: ShadingMode,
    /// The ground grid shows.
    pub grid: bool,
    /// The sky shows.
    pub sky: bool,
}

impl From<&ViewportCamera> for ViewLook {
    fn from(camera: &ViewportCamera) -> Self {
        Self {
            projection: camera.projection,
            shading: camera.shading,
            grid: camera.grid,
            sky: camera.sky,
        }
    }
}

impl Default for ViewLook {
    fn default() -> Self {
        Self::from(&ViewportCamera::default())
    }
}

impl ViewState {
    /// How the view draws: what a bar or a menu reads of the camera.
    #[must_use]
    pub fn look(&self) -> ViewLook {
        *self.look
    }

    /// Replaces the camera: every change of it goes through here.
    pub(super) fn put_camera(&mut self, camera: ViewportCamera) {
        self.look.assign(ViewLook::from(&camera));
        self.camera.assign(camera);
    }
}

impl Model for ViewState {
    fn inputs(&self, each: &mut dyn FnMut(&dyn Input)) {
        let Self {
            draw,
            meshes,
            camera,
            look,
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
            stretches: _,
            framed: _,
            pivot_of: _,
            released: _,
            previewed: _,
        } = self;
        draw.inputs(each);
        let cells: [&dyn Input; 17] = [
            meshes,
            camera,
            look,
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
