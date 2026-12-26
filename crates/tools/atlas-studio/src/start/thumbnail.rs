//! The picture of a project (`hub.md` section 11.2): the editor camera rendered clean at 1920 by
//! 1080, stored as two baseline JPEG files in the person's layer of the project folder (the
//! large picture and its 192 by 108 row copy), shown by the start screen. The [`Writer`] encodes
//! and writes them on a thread of its own, one picture in flight, a newer one replacing it; the
//! [`Loader`] decodes them for the start screen on a thread of its own. A project with neither
//! file shows the old `studio-thumbnail.png` in its row until a new picture exists, else its
//! cover.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::JoinHandle;

use atlas_core::Result;
use atlas_ui::paint::{ImageHandle, ImageSource, ImageView};

use crate::wake::Wake;

/// The large picture in a project folder.
pub const PICTURE_FILE: &str = ".atlas/studio-picture.jpg"; // fixed: hub.md 11.2, the person's layer
/// The row copy in a project folder.
pub const ROW_FILE: &str = ".atlas/studio-thumb.jpg"; // fixed: hub.md 11.2, the person's layer
/// The thumbnail written before HS-15c, still read for a row until a new picture exists.
pub const OLD_FILE: &str = ".atlas/studio-thumbnail.png"; // fixed: the name used until HS-15c
/// The suffix of the temporary name a file is written to before it is renamed over the old one.
pub const PART: &str = ".part"; // fixed: a failed write leaves the old file whole
/// The size of the large picture (16:9).
pub const PICTURE_SIZE: (u32, u32) = (1920, 1080); // fixed: hub.md 11.2, covers 1280x800 at 200 percent
/// The size of the row copy.
pub const ROW_SIZE: (u32, u32) = (192, 108); // fixed: hub.md 11.2, the 96x54 row picture at 200 percent
/// The name of the thread that decodes the start screen's pictures.
pub const LOADER_THREAD: &str = "hub pictures"; // fixed: a thread name
/// The name of the thread that writes a project's picture.
const WRITER_THREAD: &str = "project picture"; // fixed: a thread name
/// The JPEG quality of the large picture and of the row copy.
const QUALITY: (u8, u8) = (85, 90); // fixed: hub.md 11.2
/// A picture read is at most this many times the stored size per side (a bigger one is not a
/// picture the Studio wrote).
const MAX_SCALE: u32 = 2; // fixed: room for a picture of an older or newer size
/// The largest file read for the large picture and for a row.
const MAX_FILE: (u64, u64) = (16 << 20, 1 << 20); // fixed: far above a 1920x1080 and a 192x108 JPEG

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

    /// The picture fitted to `size` as a cover: the largest centred rectangle of the target's
    /// shape, each pixel the mean of the pixels it covers (area filtered, never stretched);
    /// `None` for an empty or short picture.
    #[must_use]
    pub fn cover(&self, size: (u32, u32)) -> Option<Self> {
        let (w, h) = (self.width as usize, self.height as usize);
        let (tw, th) = (size.0 as usize, size.1 as usize);
        if w == 0 || h == 0 || tw == 0 || th == 0 || self.rgba.len() < w * h * 4 {
            return None;
        }
        // The largest rectangle of the target's shape inside the picture, centred.
        let (cw, ch) = if w * th >= h * tw {
            (h * tw / th, h)
        } else {
            (w, w * th / tw)
        };
        let (cw, ch) = (cw.max(1), ch.max(1));
        let (x0, y0) = ((w - cw) / 2, (h - ch) / 2);
        let span = |t: usize, c: usize, n: usize| (t * c / n, ((t + 1) * c / n).max(t * c / n + 1));
        let mut out = Vec::with_capacity(tw * th * 4);
        for ty in 0..th {
            let (ya, yb) = span(ty, ch, th);
            for tx in 0..tw {
                let (xa, xb) = span(tx, cw, tw);
                let mut sum = [0_u64; 4];
                let mut n = 0_u64;
                for y in (y0 + ya)..(y0 + yb).min(h) {
                    let row = &self.rgba[(y * w + x0 + xa) * 4..(y * w + (x0 + xb).min(w)) * 4];
                    for p in row.chunks_exact(4) {
                        for (s, v) in sum.iter_mut().zip(p) {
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
            width: size.0,
            height: size.1,
            rgba: out,
        })
    }

    /// The baseline JPEG of the picture at `quality`.
    fn jpeg(self, quality: u8) -> Result<Vec<u8>> {
        atlas_image::Image::new(self.width, self.height, self.rgba)?.to_jpeg(quality)
    }
}

/// Writes the picture of the project folder `root` from `picture` (cover-fitted to
/// [`PICTURE_SIZE`] when it has another size) and its row copy: each file goes to a temporary
/// name first and is renamed over the old one only when both were written, so a failed write
/// keeps the old picture.
///
/// # Errors
/// `ATL-PROJECT-0005` when a file cannot be written; `ATL-IMAGE-0001` for an empty picture.
pub fn write(root: &Path, picture: &Picture) -> Result<()> {
    let large = if (picture.width, picture.height) == PICTURE_SIZE {
        picture.clone()
    } else {
        picture
            .cover(PICTURE_SIZE)
            .unwrap_or_else(|| picture.clone())
    };
    let row = large.cover(ROW_SIZE).unwrap_or_else(|| large.clone());
    let files = [
        (root.join(PICTURE_FILE), large.jpeg(QUALITY.0)?),
        (root.join(ROW_FILE), row.jpeg(QUALITY.1)?),
    ];
    let io = |action: &str, path: &Path, e: std::io::Error| {
        atlas_core::err!(
            atlas_project::errors::PROJECT_IO,
            action = action,
            path = path.display(),
            reason = e
        )
    };
    let part = |path: &Path| {
        let mut name = path.as_os_str().to_owned();
        name.push(PART);
        PathBuf::from(name)
    };
    if let Some(parent) = files[0].0.parent() {
        std::fs::create_dir_all(parent).map_err(|e| io("write", parent, e))?;
    }
    for (i, (path, bytes)) in files.iter().enumerate() {
        if let Err(e) = std::fs::write(part(path), bytes) {
            // What was written of this picture goes; the old files stay as they were.
            for (written, _) in files.iter().take(i) {
                let _ = std::fs::remove_file(part(written));
            }
            return Err(io("write", &part(path), e));
        }
    }
    for (path, _) in &files {
        std::fs::rename(part(path), path).map_err(|e| io("write", path, e))?;
    }
    Ok(())
}

/// Which of a project's pictures.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Size {
    /// The row copy (else the old thumbnail).
    Row,
    /// The large picture.
    Large,
}

/// The picture `size` of the project folder `root`, when it has one that reads and is not over
/// twice the stored size per side.
#[must_use]
pub fn read(root: &Path, which: Size) -> Option<Picture> {
    let (file, stored, max_file) = match which {
        Size::Row => (ROW_FILE, ROW_SIZE, MAX_FILE.1),
        Size::Large => (PICTURE_FILE, PICTURE_SIZE, MAX_FILE.0),
    };
    let fits = |w: u32, h: u32| w <= stored.0 * MAX_SCALE && h <= stored.1 * MAX_SCALE;
    let bytes = |path: &Path| {
        let small = std::fs::metadata(path).ok()?.len() <= max_file;
        small.then(|| std::fs::read(path).ok()).flatten()
    };
    let path = root.join(file);
    let image = if path.exists() {
        let longest = stored.0.max(stored.1) * MAX_SCALE;
        atlas_image::Image::from_jpeg(&bytes(&path)?, longest).ok()?
    } else if which == Size::Row {
        atlas_image::Image::from_png(&bytes(&root.join(OLD_FILE))?).ok()?
    } else {
        return None;
    };
    let (width, height) = (image.width(), image.height());
    fits(width, height).then(|| Picture {
        width,
        height,
        rgba: image.rgba().to_vec(),
    })
}

/// Whether the project folder `root` has its large picture.
#[must_use]
pub fn has_picture(root: &Path) -> bool {
    root.join(PICTURE_FILE).is_file()
}

/// How a picture is written ([`write`]; a test holds or counts the writes).
pub type WriteFn = dyn Fn(&Path, &Picture) -> Result<()> + Send + Sync;

/// The picture waiting for the writer and whether the writer is to stop.
#[derive(Default)]
struct Slot {
    next: Option<(PathBuf, Picture)>,
    closed: bool,
}

/// What the writer's thread shares with the Studio.
type Shared = Arc<(Mutex<Slot>, Condvar)>;

/// Writes project pictures on a thread of its own: one in flight, and a newer request replaces
/// the one still waiting. Dropping it lets the thread finish what it was given.
pub struct Writer {
    shared: Shared,
    write: Arc<WriteFn>,
    done: Receiver<(PathBuf, Result<()>)>,
    /// Writes made here when no thread could start.
    inline: Vec<(PathBuf, Result<()>)>,
    thread: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for Writer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Writer")
            .field("thread", &self.thread.is_some())
            .finish_non_exhaustive()
    }
}

impl Writer {
    /// A writer running `write` on its thread, waking the window after each picture; with no
    /// thread (the system refused one) each picture is written when it is asked for.
    #[must_use]
    pub fn start(
        write: impl Fn(&Path, &Picture) -> Result<()> + Send + Sync + 'static,
        wake: Wake,
    ) -> Self {
        let write: Arc<WriteFn> = Arc::new(write);
        let shared: Shared = Arc::default();
        let (send, done) = mpsc::channel();
        let (slot, by) = (Arc::clone(&shared), Arc::clone(&write));
        let thread = std::thread::Builder::new()
            .name(WRITER_THREAD.to_owned())
            .spawn(move || serve(&slot, by.as_ref(), &send, &wake))
            .ok();
        Self {
            shared,
            write,
            done,
            inline: Vec::new(),
            thread,
        }
    }

    /// A writer of the files of [`write`].
    #[must_use]
    pub fn of_files(wake: Wake) -> Self {
        Self::start(write, wake)
    }

    /// Asks for `picture` to be written into the project folder `root`; returns at once. A
    /// picture still waiting is replaced.
    pub fn request(&mut self, root: PathBuf, picture: Picture) {
        if self.thread.is_none() {
            let result = (self.write)(&root, &picture);
            self.inline.push((root, result));
            return;
        }
        let (lock, ready) = &*self.shared;
        lock.lock().unwrap_or_else(PoisonError::into_inner).next = Some((root, picture));
        ready.notify_one();
    }

    /// The pictures written since the last call, with the result of each.
    pub fn take_done(&mut self) -> Vec<(PathBuf, Result<()>)> {
        let mut done = std::mem::take(&mut self.inline);
        done.extend(self.done.try_iter());
        done
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        let (lock, ready) = &*self.shared;
        lock.lock().unwrap_or_else(PoisonError::into_inner).closed = true;
        ready.notify_one();
        // The picture of a closing Studio is finished, not cut short.
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The writer's thread: the next picture, written, until the writer is dropped and nothing waits.
fn serve(shared: &Shared, write: &WriteFn, done: &Sender<(PathBuf, Result<()>)>, wake: &Wake) {
    let (lock, ready) = &**shared;
    loop {
        let job = {
            let mut slot = lock.lock().unwrap_or_else(PoisonError::into_inner);
            loop {
                if let Some(job) = slot.next.take() {
                    break Some(job);
                }
                if slot.closed {
                    break None;
                }
                slot = ready.wait(slot).unwrap_or_else(PoisonError::into_inner);
            }
        };
        let Some((root, picture)) = job else {
            return;
        };
        let result = write(&root, &picture);
        // A dropped writer reads no result; the next picture is still written.
        let _ = done.send((root, result));
        wake.wake();
    }
}

/// How a picture of a folder is read ([`read`]; a test gives flat pictures).
pub type Probe = fn(&Path, Size) -> Option<Picture>;

/// A picture the [`Loader`] read: `None` when the folder has none that reads.
#[derive(Debug)]
pub struct Loaded {
    /// The project folder.
    pub path: String,
    /// Which picture.
    pub size: Size,
    /// The picture.
    pub picture: Option<Picture>,
}

/// The loader's way to its thread: the pictures asked for and the pictures read.
type Worker = (Sender<(String, Size)>, Receiver<Loaded>);

/// Reads the start screen's pictures, on a thread of its own or (a test, a screenshot) at once.
#[derive(Debug)]
pub struct Loader {
    probe: Probe,
    worker: Option<Worker>,
    /// What an inline loader read.
    read: Vec<Loaded>,
    /// The loader's thread wakes the window after each picture.
    woken: bool,
}

impl Loader {
    /// A loader that reads each picture when it is asked for (the same frame).
    #[must_use]
    pub fn inline(probe: Probe) -> Self {
        Self {
            probe,
            worker: None,
            read: Vec::new(),
            woken: false,
        }
    }

    /// A loader that reads on its thread, in the order asked, waking the window (`wake`) after
    /// each picture; with no thread (the system refused one) it reads inline.
    #[must_use]
    pub fn threaded(probe: Probe, wake: Option<Wake>) -> Self {
        let (ask, asked) = mpsc::channel::<(String, Size)>();
        let (give, read) = mpsc::channel();
        let woken = wake.is_some();
        let wake = wake.unwrap_or_default();
        let spawned = std::thread::Builder::new()
            .name(LOADER_THREAD.to_owned())
            .spawn(move || {
                // Ends when the loader is dropped (its sender with it).
                for (path, size) in asked {
                    let picture = probe(Path::new(&path), size);
                    if give
                        .send(Loaded {
                            path,
                            size,
                            picture,
                        })
                        .is_err()
                    {
                        return;
                    }
                    wake.wake();
                }
            });
        match spawned {
            Ok(_) => Self {
                probe,
                worker: Some((ask, read)),
                read: Vec::new(),
                woken,
            },
            Err(_) => Self::inline(probe),
        }
    }

    /// Whether this loader reads on a thread that wakes the window.
    #[must_use]
    pub fn wakes(&self) -> bool {
        self.worker.is_some() && self.woken
    }

    /// Asks for the picture `size` of the folder `path`.
    pub fn request(&mut self, path: &str, size: Size) {
        match &self.worker {
            Some((ask, _)) if ask.send((path.to_owned(), size)).is_ok() => {}
            _ => {
                let picture = (self.probe)(Path::new(path), size);
                self.read.push(Loaded {
                    path: path.to_owned(),
                    size,
                    picture,
                });
            }
        }
    }

    /// The pictures read since the last call, in the order asked.
    pub fn take(&mut self) -> Vec<Loaded> {
        let mut read = std::mem::take(&mut self.read);
        if let Some((_, done)) = &self.worker {
            read.extend(done.try_iter());
        }
        read
    }
}

/// The pictures the host's painter draws for the start screen, by handle.
#[derive(Clone, Debug, Default)]
pub struct Thumbnails(pub BTreeMap<u32, Arc<Picture>>);

impl ImageSource for Thumbnails {
    fn image(&self, handle: ImageHandle) -> Option<ImageView<'_>> {
        let p = self.0.get(&handle.0)?;
        Some(ImageView {
            width: p.width,
            height: p.height,
            rgba: &p.rgba,
        })
    }
}

#[cfg(test)]
#[path = "thumbnail_tests.rs"]
mod tests;
