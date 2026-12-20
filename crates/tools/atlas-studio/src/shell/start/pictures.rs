//! The project pictures of the start screen (`hub.md` section 11.2, HS-15c): what the window
//! is asked to make (on save, on close, once after an open without one), the writer it hands
//! them to, and the pictures the loader reads for the rows and the selection.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

#[cfg(test)]
use atlas_ui::paint::ImageRef;
#[cfg(test)]
use atlas_ui::UiNode;

use super::StartShell;
use crate::panel::Diagnostic;
use crate::shell::Studio;
use crate::start::thumbnail::{Loader, Picture, Size, Thumbnails, Writer};

/// A picture of the start screen: read, or asked for and not read yet.
#[derive(Debug, Default)]
pub(super) struct Cached {
    picture: Option<(u32, Arc<Picture>)>,
    pub(super) asked: bool,
}

impl Studio {
    /// The pictures the host's painter needs, when they changed since the last call; reads
    /// what the workers finished.
    pub fn take_images(&mut self) -> Option<Thumbnails> {
        self.finish_writes();
        if self.shared.project.is_some() {
            // The start screen is not shown: its large pictures are not kept.
            self.start.large.clear();
            self.take_asset_picture();
        } else {
            self.load_pictures();
        }
        self.start.images.take()
    }

    /// The project folder whose picture the window makes now: the one saved or closed since
    /// the last call, else, once its viewport has `drawn`, the one opened without a picture.
    pub fn take_picture(&mut self, drawn: bool) -> Option<PathBuf> {
        // A picture with parts missing is none.
        if self.shared.view.is_loading() {
            return None;
        }
        if let Some(root) = self.start.picture.take() {
            self.start.after_open = None;
            return Some(root);
        }
        if drawn {
            return self.start.after_open.take();
        }
        None
    }

    /// Gives the writer the picture the window made of the project folder `root`; it is
    /// written on the writer's thread.
    pub fn write_picture(&mut self, root: PathBuf, picture: Picture) {
        let wake = self.shared.wake.clone().unwrap_or_default();
        let writer = self
            .start
            .writer
            .get_or_insert_with(|| Writer::of_files(wake));
        writer.request(root, picture);
    }

    /// The folders whose large picture is kept, in order.
    #[cfg(test)]
    pub(crate) fn large_pictures(&self) -> Vec<String> {
        self.start.large.keys().cloned().collect()
    }

    /// The picture of a picture node of the start screen and its size in pixels.
    #[cfg(test)]
    pub(crate) fn start_picture(&self, node: UiNode) -> Option<(ImageRef, (u32, u32))> {
        let image = self.start_image(node)?;
        let p = self.start.given.get(&image.image.0)?;
        Some((image, (p.width, p.height)))
    }

    /// The writer's finished pictures: a failure is a console line; a written one is read again.
    fn finish_writes(&mut self) {
        let Some(writer) = self.start.writer.as_mut() else {
            return;
        };
        for (root, result) in writer.take_done() {
            match result {
                Ok(()) => {
                    let path = crate::start::recent::full_path(&root);
                    let path = path.to_string_lossy();
                    for cache in [&mut self.start.rows, &mut self.start.large] {
                        if let Some(c) = cache.get_mut(path.as_ref()) {
                            c.asked = false;
                        }
                    }
                }
                Err(e) => self.shared.report(Diagnostic::of(&e, None)),
            }
        }
    }

    /// Asks the loader for the pictures the start screen shows (every row, the large picture
    /// of the selection and its neighbours), takes what it read, and gives the host a new set
    /// when anything changed.
    fn load_pictures(&mut self) {
        let wake = self.shared.wake.clone();
        let StartShell {
            screen,
            rows,
            large,
            loader,
            inline,
            stale,
            handles: shown_handles,
            panel: shown_panel,
            given,
            next_handle,
            images,
            ..
        } = &mut self.start;
        let Some(s) = screen.as_ref() else {
            return;
        };
        let entries = s.recent.entries();
        let listed = |p: &String| entries.iter().any(|e| &e.path == p);
        if std::mem::take(stale) {
            rows.retain(|p, _| listed(p));
            for c in rows.values_mut().chain(large.values_mut()) {
                c.asked = false;
            }
        }
        let stale_wake = loader.as_ref().is_some_and(|l| !l.wakes()) && wake.is_some();
        if loader.is_none() || (stale_wake && !*inline) {
            *loader = Some(if *inline {
                Loader::inline(s.thumb)
            } else {
                Loader::threaded(s.thumb, wake)
            });
            // A new loader reads again what the last one was asked for.
            for c in rows.values_mut().chain(large.values_mut()) {
                c.asked = false;
            }
        }
        let Some(loader) = loader.as_mut() else {
            return;
        };
        // The rows first (the list fills at once), then the selection, then its neighbours.
        for e in entries {
            let c = rows.entry(e.path.clone()).or_default();
            if !std::mem::replace(&mut c.asked, true) {
                loader.request(&e.path, Size::Row);
            }
        }
        let selected = s.selected_index();
        let wanted: Vec<&str> = selected
            .into_iter()
            .flat_map(|i| [Some(i), i.checked_sub(1), i.checked_add(1)])
            .flatten()
            .filter_map(|i| entries.get(i).map(|e| e.path.as_str()))
            .collect();
        let before = large.len();
        large.retain(|p, _| wanted.contains(&p.as_str()));
        let mut changed = large.len() != before;
        for path in &wanted {
            let c = large.entry((*path).to_owned()).or_default();
            if !std::mem::replace(&mut c.asked, true) {
                loader.request(path, Size::Large);
            }
        }
        for read in loader.take() {
            let cache = match read.size {
                Size::Row => &mut *rows,
                Size::Large => &mut *large,
            };
            // A picture no longer wanted (the selection moved on) is dropped.
            if let Some(c) = cache.get_mut(&read.path) {
                c.picture = read.picture.map(|p| {
                    *next_handle = next_handle.wrapping_add(1);
                    (*next_handle, Arc::new(p))
                });
                changed = true;
            }
        }
        // The set the host draws: each row's picture and the panel's, by handle.
        let mut pictures = BTreeMap::new();
        let mut handle = |c: Option<&Cached>| {
            let (h, p) = c?.picture.as_ref()?;
            pictures.insert(*h, Arc::clone(p));
            Some(*h)
        };
        let handles: Vec<Option<u32>> = entries.iter().map(|e| handle(rows.get(&e.path))).collect();
        let panel = selected.and_then(|i| entries.get(i)).and_then(|e| {
            let big = large.get(&e.path).filter(|c| c.picture.is_some());
            handle(big.or_else(|| rows.get(&e.path)))
        });
        if changed
            || pictures.len() != given.len()
            || handles != *shown_handles
            || panel != *shown_panel
        {
            *shown_handles = handles;
            *shown_panel = panel;
            given.clone_from(&pictures);
            *images = Some(Thumbnails(pictures));
            self.redeclare.dirty = true;
        }
    }

    /// Whether the window is still to make the picture of a project that closed: the view stays as
    /// it was until then.
    pub(in crate::shell) fn picture_waits(&self) -> bool {
        let shared = &self.shared;
        shared.wake.is_some() && shared.project.is_none() && self.start.picture.is_some()
    }

    /// The view is of another project now: no picture is made of the one before.
    pub(in crate::shell) fn forget_picture(&mut self) {
        self.start.picture = None;
    }

    /// Before the open project closes: its picture is made from the view as it is now.
    pub(in crate::shell) fn picture_on_close(&mut self) {
        let root = self.shared.project.as_ref().and_then(|p| p.root());
        if let Some(root) = root.filter(|_| !self.shared.view.is_loading()) {
            self.start.picture = Some(root.to_path_buf());
        }
    }
}
