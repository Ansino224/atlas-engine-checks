//! The picture of a headless run at a tick (feature `capture`), drawn off screen through the path
//! of a window frame and of the Studio's view (`GpuFrames`) at a given size, on the software
//! adapter or on the graphics card; no window and no surface. [`Capturer`] draws a run,
//! [`CaptureArgs`] are the options of `atlas run --capture` and of a project's own binary. The
//! game interface (`UiScreen`, feature `game-ui`) is laid over the picture as the Studio's view
//! lays it over its frames (`game_ui_share::UiPaint`, the calls of `view_run::UiFrames`), with
//! the run's state and focus moves; a headless run has no pointer and no debug overlay.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use atlas_core::{AtlasError, Result};
use atlas_image::Image;
use atlas_rhi::DeviceKind;
pub use atlas_rhi::Gpu;

use crate::frames::GpuFrames;
#[cfg(feature = "game-ui")]
use crate::FrameRenderer as _;
use crate::ProjectRun;

/// The largest side of a picture, in pixels.
pub const MAX_SIDE: u32 = 4096; // fixed: 64 MiB of pixels read back, above any reference picture
/// The size of a picture when none is given: large enough to look at, 16 by 9.
pub const DEFAULT_SIZE: (u32, u32) = (640, 360); // fixed: a quarter of the default window

/// The device a picture is drawn on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Adapter {
    /// The software adapter (on Windows, WARP): the same picture on every machine.
    #[default]
    Software,
    /// The graphics card.
    Card,
}

impl Adapter {
    /// Reads `software` or `card`.
    ///
    /// # Errors
    /// `InvalidArgument` for another word.
    pub fn parse(text: &str) -> Result<Self> {
        match text {
            "software" => Ok(Self::Software),
            "card" => Ok(Self::Card),
            other => Err(AtlasError::InvalidArgument(format!(
                "`{other}` is not an adapter: use `software` or `card`"
            ))),
        }
    }

    /// The word [`Adapter::parse`] reads.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Software => "software",
            Self::Card => "card",
        }
    }

    /// Opens the device.
    ///
    /// # Errors
    /// `ATL-RHI-0001` when the machine has no such adapter, `ATL-RHI-0002` when the device
    /// cannot be created.
    pub fn open(self) -> Result<Gpu> {
        match self {
            Self::Software => Gpu::headless_software(),
            Self::Card => Gpu::headless(),
        }
    }
}

/// Whether `error` says that the machine has no such adapter at all.
#[must_use]
pub fn is_no_adapter(error: &AtlasError) -> bool {
    error.code() == atlas_rhi::errors::NO_ADAPTER.code
}

/// The word that keys a reference picture to the device it was drawn on: the kind of adapter and
/// the graphics interface (`software-dx12`, `discrete-vulkan`). Two software rasterisers of
/// different interfaces draw different edges, so each has its own references.
#[must_use]
pub fn adapter_key(gpu: &Gpu) -> String {
    let info = gpu.adapter_info();
    let kind = match info.kind {
        DeviceKind::Discrete => "discrete",
        DeviceKind::Integrated => "integrated",
        DeviceKind::Virtual => "virtual",
        DeviceKind::Software => "software",
        DeviceKind::Other => "other",
    };
    format!("{kind}-{}", info.backend.to_lowercase())
}

/// Refuses a size that is not 1 to [`MAX_SIDE`] each way.
fn check_size(size: (u32, u32)) -> Result<()> {
    let fits = |side: u32| (1..=MAX_SIDE).contains(&side);
    if fits(size.0) && fits(size.1) {
        return Ok(());
    }
    Err(AtlasError::InvalidArgument(format!(
        "a picture is 1 to {MAX_SIDE} pixels each way, not {}x{}",
        size.0, size.1
    )))
}

/// Draws the pictures of one run.
pub struct Capturer {
    frames: GpuFrames,
    /// The run's interface and how many of its focus moves it applied.
    #[cfg(feature = "game-ui")]
    ui: Option<(crate::game_ui_share::UiPaint, usize)>,
    /// The scene the interface is of.
    #[cfg(feature = "game-ui")]
    turn: u32,
}

/// The interface of the scene `run` plays, with none of its moves applied.
#[cfg(feature = "game-ui")]
fn ui_of(run: &ProjectRun) -> Result<Option<(crate::game_ui_share::UiPaint, usize)>> {
    let view = run.ui_view().transpose()?;
    Ok(view.map(|view| (crate::game_ui_share::UiPaint::alone(view), 0)))
}

impl std::fmt::Debug for Capturer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Capturer").finish_non_exhaustive()
    }
}

impl Capturer {
    /// A capturer of `run` on `gpu`: the run's meshes, textures and materials are uploaded once.
    ///
    /// # Errors
    /// An error of the graphics layer; an interface font that does not load.
    pub fn new(run: &ProjectRun, gpu: Arc<Gpu>) -> Result<Self> {
        Ok(Self {
            frames: GpuFrames::of(run, gpu)?,
            #[cfg(feature = "game-ui")]
            ui: ui_of(run)?,
            #[cfg(feature = "game-ui")]
            turn: run.meshes.turn(),
        })
    }

    /// The picture of `run` as it is now (the run this capturer was made of), `size` in pixels.
    ///
    /// # Errors
    /// `InvalidArgument` for a size that is not 1 to [`MAX_SIDE`] each way; a failure of the
    /// graphics layer, or the messages its validation collected.
    pub fn picture(&mut self, run: &ProjectRun, size: (u32, u32)) -> Result<Image> {
        check_size(size)?;
        let snapshot = run.extract();
        let picture = snapshot.fit.picture(size);
        #[cfg(feature = "game-ui")]
        if self.turn != run.meshes.turn() {
            (self.ui, self.turn) = (ui_of(run)?, run.meshes.turn());
            self.frames.show_views(Vec::new());
        }
        #[cfg(feature = "game-ui")]
        if let Some((paint, seen)) = self.ui.as_mut() {
            let nav = run.ui_nav();
            // Moves taken by someone else since the last picture start the count again.
            let new = nav.get(*seen..).unwrap_or(nav);
            paint.publish(run.ui_state(), new);
            *seen = nav.len();
            paint.paint(picture.size())?;
            self.frames.show_views(paint.shown());
        }
        #[cfg_attr(
            not(feature = "game-ui"),
            expect(unused_mut, reason = "the interface is laid over the pixels")
        )]
        let mut pixels = self.frames.draw(&snapshot, picture.size())?;
        #[cfg(feature = "game-ui")]
        if let Some((paint, _)) = &self.ui {
            paint.over(&mut pixels, picture.width);
        }
        self.frames.errors().check()?;
        Image::new(size.0, size.1, crate::bars::padded(pixels, picture, size))
    }
}

/// One picture of a run to take.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shot {
    /// The tick after which it is taken (0: before the first).
    pub tick: u64,
    /// The PNG file it is written to.
    pub file: PathBuf,
}

/// The pictures a run takes: `--capture <tick>:<file.png>` (repeatable), `--capture-size
/// <width>x<height>` and `--capture-adapter software|card`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CaptureArgs {
    /// The pictures, in the order given.
    pub shots: Vec<Shot>,
    /// Their size in pixels.
    pub size: (u32, u32),
    /// The device they are drawn on.
    pub adapter: Adapter,
}

impl Default for CaptureArgs {
    fn default() -> Self {
        Self {
            shots: Vec::new(),
            size: DEFAULT_SIZE,
            adapter: Adapter::Software,
        }
    }
}

impl CaptureArgs {
    /// Reads `option` with the argument `next` gives; `false` when it is not one of these options.
    ///
    /// # Errors
    /// `InvalidArgument` naming the bad argument.
    pub fn read<'a>(
        &mut self,
        option: &str,
        next: &mut dyn FnMut() -> Option<&'a str>,
    ) -> Result<bool> {
        let bad = |what: &str| AtlasError::InvalidArgument(format!("`{option}` needs {what}"));
        match option {
            "--capture" => {
                let what = "a tick and a PNG file (`330:jump.png`)";
                let (tick, file) = next()
                    .and_then(|v| v.split_once(':'))
                    .ok_or_else(|| bad(what))?;
                let tick = tick.parse().map_err(|_| bad(what))?;
                let file = PathBuf::from(file);
                if !is_png(&file) {
                    return Err(bad(what));
                }
                self.shots.push(Shot { tick, file });
            }
            "--capture-size" => {
                let what = "a size in pixels (`640x360`)";
                let (w, h) = next()
                    .and_then(|v| v.split_once('x'))
                    .ok_or_else(|| bad(what))?;
                let side = |text: &str| text.parse::<u32>().map_err(|_| bad(what));
                self.size = (side(w)?, side(h)?);
                check_size(self.size)?;
            }
            "--capture-adapter" => {
                self.adapter = Adapter::parse(next().ok_or_else(|| bad("an adapter"))?)?;
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// The tick of the last picture (`None` without pictures): the ticks a run needs.
    #[must_use]
    pub fn last_tick(&self) -> Option<u64> {
        self.shots.iter().map(|s| s.tick).max()
    }

    /// Refuses pictures of a run that is not `plain` (it has a window, a view or control lines)
    /// or that ends at `frames` ticks, before the last of them.
    ///
    /// # Errors
    /// `InvalidArgument` naming the reason.
    pub fn check(&self, frames: Option<u64>, plain: bool) -> Result<()> {
        let Some(last) = self.last_tick() else {
            return Ok(());
        };
        if !plain {
            return Err(AtlasError::InvalidArgument(
                "`--capture` takes pictures of a headless run: no `--window`, `--view` or `--control`"
                    .into(),
            ));
        }
        if frames.is_some_and(|f| f < last) {
            return Err(AtlasError::InvalidArgument(format!(
                "`--capture {last}:...` is after the last tick of `--frames`"
            )));
        }
        Ok(())
    }

    /// The options as arguments (nothing without pictures).
    #[must_use]
    pub fn args(&self) -> Vec<OsString> {
        if self.shots.is_empty() {
            return Vec::new();
        }
        let mut out: Vec<OsString> = Vec::new();
        for shot in &self.shots {
            let mut value = OsString::from(format!("{}:", shot.tick));
            value.push(&shot.file);
            out.extend(["--capture".into(), value]);
        }
        let (w, h) = self.size;
        out.extend(["--capture-size".into(), format!("{w}x{h}").into()]);
        out.extend(["--capture-adapter".into(), self.adapter.word().into()]);
        out
    }
}

/// Whether `file` is named as a PNG picture: a capture writes nothing else.
#[must_use]
pub fn is_png(file: &Path) -> bool {
    file.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("png"))
}

/// Writes the picture as a PNG file, making its folder.
///
/// # Errors
/// `ATL-PROJECT-0005` naming the file.
pub fn write_png(file: &Path, image: &Image) -> Result<()> {
    let png = image.to_png()?;
    let folder = file.parent().map_or(Ok(()), std::fs::create_dir_all);
    folder
        .and_then(|()| std::fs::write(file, png))
        .map_err(|e| crate::project_main::file_error("write", file, &e))
}

/// The pictures a run takes as it ticks.
pub(crate) struct Shots {
    args: CaptureArgs,
    capturer: Option<(Capturer, String)>,
    /// Taken by the first picture.
    open: Option<OpenDevice>,
}

/// Opens the device of the pictures.
type OpenDevice = Box<dyn FnOnce(Adapter) -> Result<Gpu>>;

impl Shots {
    pub(crate) fn new(args: CaptureArgs) -> Self {
        Self::opened_by(args, Box::new(Adapter::open))
    }

    /// [`Shots::new`] with the device opened by `open`.
    pub(crate) fn opened_by(args: CaptureArgs, open: OpenDevice) -> Self {
        Self {
            args,
            capturer: None,
            open: Some(open),
        }
    }

    /// Takes the pictures of the run's tick, each with its line to `out`; the device opens at
    /// the first one.
    pub(crate) fn take(&mut self, run: &ProjectRun, out: &mut dyn FnMut(String)) -> Result<()> {
        let (tick, size) = (run.ticks(), self.args.size);
        for shot in self.args.shots.iter().filter(|s| s.tick == tick) {
            if let Some(open) = self.open.take() {
                let set_up = || {
                    let gpu = Arc::new(open(self.args.adapter)?);
                    let key = adapter_key(&gpu);
                    Ok::<_, AtlasError>((Capturer::new(run, gpu)?, key))
                };
                self.capturer = Some(run.work("capture.set-up", set_up)?);
            }
            let Some((capturer, key)) = self.capturer.as_mut() else {
                continue;
            };
            let taken = run.work("capture.picture", || {
                write_png(&shot.file, &capturer.picture(run, size)?)
            });
            capturer.frames.warnings().for_each(&mut *out);
            if taken.is_err() {
                // What the device said of the failure.
                for error in capturer.frames.errors().unsaid() {
                    out(crate::gpu_lines::gpu_line(&error));
                }
            }
            taken?;
            out(format!(
                "atlas run: captured tick {tick} to {} ({}x{}, {key})",
                shot.file.display(),
                size.0,
                size.1
            ));
        }
        Ok(())
    }
}
