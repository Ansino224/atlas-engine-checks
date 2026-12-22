//! The picture of the inspected asset on the surface (SH-7), drawn by the host as the start
//! screen's pictures are; and what a link to a file does (the code editor, else Files).

use std::collections::BTreeMap;
use std::sync::Arc;

use atlas_reflect::Value;
use atlas_rhi::Gpu;
use atlas_ui::{UiNode, UiTree};

use crate::editor::Place;
use crate::panel::{arg_text, Diagnostic};
use crate::panels::{asset, files, inspector};
use crate::shell::Studio;
use crate::start::thumbnail::Thumbnails;

/// What the handles of these pictures have over the start screen's.
const OWN: u32 = 1 << 31; // fixed: the start screen counts its own from 1

/// The picture the host has and the node that shows it.
#[derive(Debug, Default)]
pub(super) struct Shown {
    given: Option<u32>,
    pub(super) node: Option<(UiNode, u32)>,
}

impl Studio {
    /// Draws the viewport's materials and the previews with `gpu`, the window's device; `None`
    /// lets go of it.
    pub fn set_device(&mut self, gpu: Option<&Gpu>) {
        if gpu.is_none() {
            self.shared.view.meshes.forget_pipelines();
        }
        self.shared.shaders.set_gpu(gpu);
        self.load_behind();
    }

    /// The view loads its files on threads once the window can be woken, and makes their
    /// pipelines there on its device.
    pub(in crate::shell) fn load_behind(&mut self) {
        let shared = &mut self.shared;
        let gpu = shared.shaders.gpu();
        shared.view.load_behind(shared.wake.as_ref(), gpu);
    }

    /// Gives the host the picture of the inspected asset when it is another one.
    pub(super) fn take_asset_picture(&mut self) {
        let asset = self.shared.shaders.asset();
        let picture = asset.and_then(|a| a.numbered_picture());
        let handle = picture.map(|(n, _)| OWN | n);
        if handle == self.start.asset.given {
            return;
        }
        let pictures = picture.map(|(n, p)| (OWN | n, Arc::clone(p)));
        self.start.images = Some(Thumbnails(pictures.into_iter().collect()));
        self.start.asset.given = handle;
        // The start screen gives its own again when it comes back.
        self.start.given = BTreeMap::new();
        self.redeclare.dirty = true;
    }

    /// Finds the node that shows the picture; another node or another picture is painted.
    pub(super) fn asset_configure(&mut self, tree: &mut UiTree) {
        let node = self.start.asset.given.and_then(|handle| {
            let panel = Self::panels_content(tree, inspector::ID)?;
            let node = crate::panel::path_from(tree, panel, &[asset::PREVIEW.to_owned()])?;
            Some((node, handle))
        });
        if node != self.start.asset.node {
            self.start.asset.node = node;
            if let Some((node, _)) = node {
                let _ = tree.mark_paint(node);
            }
        }
    }

    /// The picture a node shows.
    #[cfg(test)]
    pub(crate) fn asset_picture(
        &self,
        node: UiNode,
    ) -> Option<Arc<crate::start::thumbnail::Picture>> {
        let (_, handle) = self.start.asset.node.filter(|(n, _)| *n == node)?;
        let (n, picture) = self.shared.shaders.asset()?.numbered_picture()?;
        (OWN | n == handle).then(|| Arc::clone(picture))
    }

    /// Shows the file at `path` in the Files panel.
    pub(in crate::shell) fn show_file(&mut self, path: &str) {
        self.show_panel(files::ID);
        self.shared.reveal_file(path);
    }

    /// Opens the project file `{path}` at `{line}` and `{column}` in the code editor, or shows it
    /// in Files without one.
    pub(in crate::shell) fn edit_file(&mut self, args: &Value) {
        let root = self.shared.project.as_ref().and_then(|p| p.root());
        let (Some(path), Some(root)) = (arg_text(args, "path"), root) else {
            return;
        };
        let number = |name| arg_text(args, name).and_then(|n| n.parse().ok());
        let place = Place {
            path: root.join(&path),
            line: number("line").unwrap_or(1),
            column: number("column"),
        };
        match self.shared.editor.as_mut().map(|open| open(&place)) {
            None | Some(Ok(false)) => self.show_file(&path),
            Some(Ok(true)) => {}
            Some(Err(e)) => self.shared.report(Diagnostic::of(&e, None)),
        }
    }
}
