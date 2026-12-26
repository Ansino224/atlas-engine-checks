//! A window that exists only for a test: a real [`Surface`] whose images are textures, and whose
//! faults are the test's to choose. What a host does when its window is lost, outdated, slow or
//! refused is tested through it on any device, with no window and no fault of a real driver
//! (runtime robustness RR-4).

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::surface::{Images, Missed, Parts};
use crate::{Gpu, Surface, SurfaceFrame, Texture, TextureFormat, TextureUsage};

/// The format of the images.
const FORMAT: TextureFormat = TextureFormat::Rgba8UnormSrgb; // fixed: what the read-back tests compare

/// What goes wrong the next time the surface is used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceFault {
    /// The window lost its images (a display change, a return from sleep).
    Lost,
    /// The images do not fit the window any more.
    Outdated,
    /// No image came in time.
    Timeout,
    /// The window cannot be seen.
    Occluded,
    /// The graphics library refuses to give an image.
    Refused,
    /// The graphics library refuses to make the images for the window's size.
    RefusedSize,
}

#[derive(Default)]
struct State {
    faults: VecDeque<SurfaceFault>,
    always: Option<SurfaceFault>,
    made: u64,
    alive: usize,
    most_alive: usize,
    unready: u64,
    configured: u64,
    image: Option<wgpu::Texture>,
}

impl State {
    /// The fault of an image request, or of making the images for a `size`.
    fn fault(&mut self, size: bool) -> Option<SurfaceFault> {
        let fits = |f: &SurfaceFault| (*f == SurfaceFault::RefusedSize) == size;
        if self.faults.front().is_some_and(fits) {
            return self.faults.pop_front();
        }
        self.always.filter(fits)
    }
}

/// A window of a test; a clone is the same window.
#[derive(Clone, Default)]
pub struct TestWindow(Arc<Mutex<State>>);

impl TestWindow {
    /// A window that works.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The window's surface (it presents with or without vertical sync), `size` physical pixels: the images are made on the device that asks
    /// for them.
    #[must_use]
    pub fn surface(&self, size: (u32, u32)) -> Surface {
        let window = self.clone();
        let remake = Box::new(move || Ok(Box::new(Chain::new(&window)) as Box<dyn Images>));
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: FORMAT.to_wgpu(),
            color_space: wgpu::SurfaceColorSpace::Auto,
            width: 1,
            height: 1,
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode: wgpu::CompositeAlphaMode::Auto,
            view_formats: Vec::new(),
        };
        Surface::of(Parts {
            images: Box::new(Chain::new(self)),
            remake,
            modes: vec![wgpu::PresentMode::Fifo, wgpu::PresentMode::Immediate],
            config,
            format: FORMAT,
            size,
        })
    }

    /// The next use of the surface that `fault` can stop sees it; several wait in order.
    pub fn fault(&self, fault: SurfaceFault) {
        self.state().faults.push_back(fault);
    }

    /// Every use from now on that `fault` can stop sees it; `None`: the window works again.
    pub fn always(&self, fault: Option<SurfaceFault>) {
        self.state().always = fault;
    }

    /// How many times the window's images were made, the first time included.
    #[must_use]
    pub fn made(&self) -> u64 {
        self.state().made
    }

    /// The most sets of images the window had at once: a real one has room for one.
    #[must_use]
    pub fn most_alive(&self) -> usize {
        self.state().most_alive
    }

    /// The sets of images the window has now.
    #[must_use]
    pub fn alive(&self) -> usize {
        self.state().alive
    }

    /// Images asked for before they were made for a size: the graphics library panics on it.
    #[must_use]
    pub fn unready(&self) -> u64 {
        self.state().unready
    }

    /// How many times images were made for a size and a presentation mode.
    #[must_use]
    pub fn configured(&self) -> u64 {
        self.state().configured
    }

    /// The pixels of the last image, which `gpu` drew; `None` before the first one.
    #[must_use]
    pub fn picture(&self, gpu: &Gpu) -> Option<Vec<u8>> {
        let image = self.state().image.clone()?;
        gpu.read_texture(&Texture::wrap(image, FORMAT)).ok()
    }
}

/// One set of images of the window.
struct Chain {
    window: TestWindow,
    /// The size they were made for.
    size: Mutex<Option<(u32, u32)>>,
}

impl Chain {
    fn new(window: &TestWindow) -> Self {
        let mut state = window.state();
        state.made += 1;
        state.alive += 1;
        state.most_alive = state.most_alive.max(state.alive);
        state.image = None;
        drop(state);
        Self {
            window: window.clone(),
            size: Mutex::new(None),
        }
    }
}

impl Drop for Chain {
    fn drop(&mut self) {
        self.window.state().alive -= 1;
    }
}

impl Images for Chain {
    fn configure(
        &self,
        _: &Gpu,
        config: &wgpu::SurfaceConfiguration,
    ) -> std::result::Result<(), String> {
        let refused = {
            let mut state = self.window.state();
            state.configured += 1;
            state.fault(true).is_some()
        };
        let mut size = self.size.lock().unwrap_or_else(PoisonError::into_inner);
        *size = (!refused).then_some((config.width, config.height));
        if refused {
            return Err("a test refused the size".to_owned());
        }
        Ok(())
    }

    fn next(
        &self,
        gpu: &Gpu,
        format: TextureFormat,
    ) -> std::result::Result<(SurfaceFrame, bool), Missed> {
        let size = *self.size.lock().unwrap_or_else(PoisonError::into_inner);
        let mut state = self.window.state();
        let Some((width, height)) = size else {
            state.unready += 1;
            return Err(Missed::Lost("the images were never made".to_owned()));
        };
        if let Some(fault) = state.fault(false) {
            return Err(match fault {
                SurfaceFault::Outdated => Missed::Outdated,
                SurfaceFault::Timeout => Missed::Timeout,
                SurfaceFault::Occluded => Missed::Occluded,
                SurfaceFault::Lost | SurfaceFault::Refused | SurfaceFault::RefusedSize => {
                    Missed::Lost(format!("{fault:?}, by a test"))
                }
            });
        }
        let kept = state.image.take();
        let image = match kept.filter(|i| (i.width(), i.height()) == (width, height)) {
            Some(image) => image,
            None => gpu
                .create_texture(
                    "window image",
                    width,
                    height,
                    format,
                    TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
                )
                .map_err(|e| Missed::Lost(e.to_string()))?
                .raw
                .clone(),
        };
        state.image = Some(image.clone());
        Ok((SurfaceFrame::of(Texture::wrap(image, format), None), false))
    }
}
