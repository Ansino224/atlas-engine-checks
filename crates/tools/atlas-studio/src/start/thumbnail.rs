//! The thumbnail of a project: a small picture of its viewport written when it is saved
//! (`.atlas/studio-thumbnail.png`, the person's layer of the project folder, like the layout and
//! the camera), shown on the start screen. A project that was never saved with a viewport has
//! none and its row shows no picture.

use std::path::Path;

use atlas_core::Result;
use atlas_ui::paint::{ImageHandle, ImageSource, ImageView};

/// The thumbnail file in a project folder.
pub const THUMBNAIL_FILE: &str = ".atlas/studio-thumbnail.png"; // fixed: the user layer of the project folder
/// The size of a thumbnail in pixels (16:9).
pub const THUMB_SIZE: (u32, u32) = (128, 72); // fixed: twice the logical size of the row's picture
/// The largest thumbnail file read (a bigger one is not a thumbnail the Studio wrote).
const MAX_FILE: u64 = 1 << 20; // fixed: far above a 128x72 PNG

/// A picture: RGBA rows, top to bottom.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// `width * height * 4` bytes.
    pub rgba: Vec<u8>,
}

impl Picture {
    /// A picture of one colour.
    #[must_use]
    pub fn solid(width: u32, height: u32, rgba: [u8; 4]) -> Self {
        let n = (width as usize) * (height as usize);
        Self {
            width,
            height,
            rgba: rgba.repeat(n),
        }
    }

    /// `rgba` (`width` by `height`) shrunk to [`THUMB_SIZE`], each pixel the mean of the
    /// pixels it covers (the centre crop that keeps 16:9); `None` for an empty or short image.
    #[must_use]
    pub fn thumbnail_of(rgba: &[u8], width: u32, height: u32) -> Option<Self> {
        let (w, h) = (width as usize, height as usize);
        if w == 0 || h == 0 || rgba.len() < w * h * 4 {
            return None;
        }
        let (tw, th) = (THUMB_SIZE.0 as usize, THUMB_SIZE.1 as usize);
        // The largest 16:9 rectangle inside the image, centred.
        let (cw, ch) = if w * th >= h * tw {
            (h * tw / th, h)
        } else {
            (w, w * th / tw)
        };
        let (cw, ch) = (cw.max(1), ch.max(1));
        let (x0, y0) = ((w - cw) / 2, (h - ch) / 2);
        let mut out = Vec::with_capacity(tw * th * 4);
        for ty in 0..th {
            let (ya, yb) = (
                y0 + ty * ch / th,
                y0 + ((ty + 1) * ch / th).max(ty * ch / th + 1),
            );
            for tx in 0..tw {
                let (xa, xb) = (
                    x0 + tx * cw / tw,
                    x0 + ((tx + 1) * cw / tw).max(tx * cw / tw + 1),
                );
                let mut sum = [0_u64; 4];
                let mut n = 0_u64;
                for y in ya..yb.min(h) {
                    for x in xa..xb.min(w) {
                        let p = (y * w + x) * 4;
                        for (s, v) in sum.iter_mut().zip(&rgba[p..p + 4]) {
                            *s += u64::from(*v);
                        }
                        n += 1;
                    }
                }
                out.extend(
                    sum.iter()
                        .map(|s| u8::try_from(s / n.max(1)).unwrap_or(u8::MAX)),
                );
            }
        }
        Some(Self {
            width: THUMB_SIZE.0,
            height: THUMB_SIZE.1,
            rgba: out,
        })
    }
}

/// Writes the thumbnail of the viewport picture `rgba` (`width` by `height`) into the project
/// folder `root`; an empty picture writes nothing.
///
/// # Errors
/// `ATL-PROJECT-0005` when the file cannot be written.
pub fn write(root: &Path, rgba: &[u8], width: u32, height: u32) -> Result<()> {
    let Some(picture) = Picture::thumbnail_of(rgba, width, height) else {
        return Ok(());
    };
    let png = atlas_ui::paint::png::encode_rgba(picture.width, picture.height, &picture.rgba);
    let path = root.join(THUMBNAIL_FILE);
    let io = |e: std::io::Error| {
        atlas_core::err!(
            atlas_project::errors::PROJECT_IO,
            action = "write",
            path = path.display(),
            reason = e
        )
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(io)?;
    }
    std::fs::write(&path, png).map_err(io)
}

/// The thumbnail of the project folder `root`, when it has one that reads.
#[must_use]
pub fn read(root: &Path) -> Option<Picture> {
    let path = root.join(THUMBNAIL_FILE);
    if std::fs::metadata(&path).ok()?.len() > MAX_FILE {
        return None;
    }
    let image = atlas_image::Image::from_png(&std::fs::read(path).ok()?).ok()?;
    let (width, height) = (image.width(), image.height());
    (width <= THUMB_SIZE.0 * 4 && height <= THUMB_SIZE.1 * 4).then(|| Picture {
        width,
        height,
        rgba: image.rgba().to_vec(),
    })
}

/// The pictures the host's painter draws for the start screen; the handle is the index.
#[derive(Clone, Debug, Default)]
pub struct Thumbnails(pub Vec<Picture>);

impl ImageSource for Thumbnails {
    fn image(&self, handle: ImageHandle) -> Option<ImageView<'_>> {
        let p = self.0.get(usize::try_from(handle.0).ok()?)?;
        Some(ImageView {
            width: p.width,
            height: p.height,
            rgba: &p.rgba,
        })
    }
}
