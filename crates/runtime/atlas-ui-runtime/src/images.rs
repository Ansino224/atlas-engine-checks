//! The pictures of image elements: decoded RGBA by name, given to the software painter.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

use atlas_core::{AtlasError, Result};
use atlas_image::Image;
use atlas_ui::paint::{ImageHandle, ImageSource, ImageView};

use crate::document::Element;
use crate::model::Screen;

/// The largest side of a picture of the interface.
const MAX_SIDE: u32 = 4096; // fixed: an interface picture, not a texture atlas

#[derive(Clone)]
struct Picture {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

/// The pictures by name; a handle is the index of a name in name order.
#[derive(Clone, Default)]
pub struct UiImages {
    pictures: Arc<BTreeMap<String, Picture>>,
}

impl std::fmt::Debug for UiImages {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UiImages")
            .field("names", &self.pictures.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl UiImages {
    /// No picture.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds the picture `name`: `width * height` pixels, four bytes each (straight alpha).
    ///
    /// # Errors
    /// `InvalidArgument` for an empty or too large picture, or bytes that do not match the size.
    pub fn insert(&mut self, name: &str, width: u32, height: u32, rgba: Vec<u8>) -> Result<()> {
        let fits = (1..=MAX_SIDE).contains(&width) && (1..=MAX_SIDE).contains(&height);
        if !fits || rgba.len() != width as usize * height as usize * 4 {
            return Err(AtlasError::InvalidArgument(format!(
                "the picture `{name}` is not {width} by {height} RGBA pixels of at most {MAX_SIDE} a side"
            )));
        }
        Arc::make_mut(&mut self.pictures).insert(
            name.to_owned(),
            Picture {
                width,
                height,
                rgba,
            },
        );
        Ok(())
    }

    /// The pictures the image elements of `screens` name, read as PNG files of the project in
    /// `dir`; a picture that cannot be read is left out with a warning line (its element draws
    /// nothing).
    #[must_use]
    pub fn load(dir: &Path, screens: &[Screen]) -> (Self, Vec<String>) {
        fn names(list: &[Element], out: &mut BTreeSet<String>) {
            for e in list {
                out.extend(e.image.clone());
                names(&e.children, out);
            }
        }
        let mut wanted = BTreeSet::new();
        for s in screens {
            names(&s.document.elements, &mut wanted);
        }
        let mut images = Self::new();
        let mut warnings = Vec::new();
        for name in wanted {
            let read = std::fs::read(dir.join(&name))
                .map_err(|e| e.to_string())
                .and_then(|bytes| Image::from_png(&bytes).map_err(|e| e.to_string()))
                .and_then(|image| {
                    let (w, h) = (image.width(), image.height());
                    images
                        .insert(&name, w, h, image.rgba().to_vec())
                        .map_err(|e| e.to_string())
                });
            if let Err(reason) = read {
                warnings.push(format!(
                    "atlas run: warning: the interface picture {name} is not shown: {reason}"
                ));
            }
        }
        (images, warnings)
    }

    /// The handle of the picture `name`.
    #[must_use]
    pub fn handle(&self, name: &str) -> Option<ImageHandle> {
        let i = self.pictures.keys().position(|k| k == name)?;
        u32::try_from(i).ok().map(ImageHandle)
    }
}

impl ImageSource for UiImages {
    fn image(&self, handle: ImageHandle) -> Option<ImageView<'_>> {
        let p = self.pictures.values().nth(handle.0 as usize)?;
        Some(ImageView {
            width: p.width,
            height: p.height,
            rgba: &p.rgba,
        })
    }
}
