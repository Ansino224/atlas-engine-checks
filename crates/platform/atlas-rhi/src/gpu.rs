//! The GPU device: adapter selection, error capture and synchronous readback.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::thread::{self, ThreadId};

use atlas_core::{err, Result};

use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use crate::adapter::{choose, in_turn, instance_for, rounds, Want};
use crate::caps::{format_caps, limits_of, Capabilities, Features};
use crate::error_sink::{GpuError, GpuErrors, Sink};
use crate::errors::{
    DEVICE_LOST, DEVICE_REQUEST_FAILED, PIPELINE_FAILED, READBACK_FAILED, SURFACE_FAILED,
};
use crate::{Buffer, PresentMode, Surface, TextureFormat};

/// The largest texture side Atlas asks any device for: the device is created with
/// `min(adapter maximum, TEXTURE_SIDE_CAP)` (gpu-interface-v1 section 5.2), so a laptop and a
/// workstation that both reach it behave the same.
// fixed: documented cap of gpu-interface-v1 section 5.2 (the common desktop maximum)
pub const TEXTURE_SIDE_CAP: u32 = 16_384;

/// Kind of graphics device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceKind {
    /// Dedicated graphics card.
    Discrete,
    /// Graphics integrated in the processor.
    Integrated,
    /// Virtual machine device.
    Virtual,
    /// Software renderer.
    Software,
    /// Anything else.
    Other,
}

/// Description of the selected adapter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdapterInfo {
    /// Device name reported by the driver.
    pub name: String,
    /// Graphics API in use (for example `Vulkan` or `Dx12`).
    pub backend: String,
    /// Kind of device.
    pub kind: DeviceKind,
}

/// A graphics device and its queue. Cheap to share behind a reference; all resource creation and
/// submission goes through it.
pub struct Gpu {
    pub(crate) device: wgpu::Device,
    pub(crate) queue: wgpu::Queue,
    info: AdapterInfo,
    /// The errors of this value ([`Gpu::take_errors`]); the device's handler fills it through
    /// `routes`.
    errors: GpuErrors,
    /// Where the device's uncaptured errors go: shared by every value on the same device.
    routes: Arc<Routes>,
    /// Why the device was lost, once its device-lost callback ran (L-rhi-08).
    lost: Arc<Mutex<Option<String>>>,
    /// True for a handle to the shared test device: dropping it closes nothing.
    shared: bool,
    pub(crate) timestamps: bool,
    /// The largest texture side the adapter supports (the device may ask for less).
    adapter_texture_side: u32,
    caps: Capabilities,
    /// The turn of [`Gpu::pipeline_turn`], on DirectX 12 only; one per device.
    pipelines: Option<Arc<Mutex<()>>>,
    /// The pipelines made through this value that are refused: a part of their label and how
    /// many are left ([`Gpu::inject_pipeline_failure_of`]).
    #[cfg(any(test, feature = "test-device"))]
    refuse_pipelines: Mutex<Vec<(String, u32)>>,
    /// The adapters passed over, open as long as the device (L-rhi-13).
    others: Arc<Vec<wgpu::Adapter>>,
    /// Taken when the device is dropped and released after every field above has dropped
    /// (fields drop in declaration order): the device closes inside the process-wide turn.
    closing: Option<Turn>,
}

impl Drop for Gpu {
    fn drop(&mut self) {
        if !self.shared {
            self.closing = Some(LIFETIME.enter());
        }
    }
}

/// Names a device ([`Gpu::device_id`]); holding it keeps nothing of the device.
#[derive(Clone, Debug)]
pub struct DeviceId(Weak<Mutex<Option<String>>>);

impl PartialEq for DeviceId {
    fn eq(&self, other: &Self) -> bool {
        Weak::ptr_eq(&self.0, &other.0)
    }
}

/// One error sink and the thread it listens on (`None`: every thread).
type Route = (Option<ThreadId>, Weak<Sink>);

/// Routes a device's uncaptured errors to the `Gpu` values that use it. The graphics library calls
/// the handler on the thread whose call made the error, so a handle to the shared test device
/// registers its thread and sees only its own errors (a test runs on its own thread). An error on
/// a thread without a live handle goes to every live sink: never lost, at worst seen twice.
#[derive(Default)]
struct Routes {
    sinks: Mutex<Vec<Route>>,
}

impl Routes {
    fn add(&self, thread: Option<ThreadId>, errors: &GpuErrors) {
        self.sinks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((thread, Arc::downgrade(&errors.0)));
    }

    /// What listened with `from` listens with `to`.
    fn swap(&self, from: &GpuErrors, to: &GpuErrors) {
        let mut sinks = self.sinks.lock().unwrap_or_else(PoisonError::into_inner);
        for (_, sink) in sinks.iter_mut() {
            if std::ptr::eq(sink.as_ptr(), Arc::as_ptr(&from.0)) {
                *sink = Arc::downgrade(&to.0);
            }
        }
    }

    #[cfg(any(test, feature = "test-device"))]
    fn clear(&self) {
        self.sinks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
    }

    fn deliver(&self, message: &str) {
        let here = thread::current().id();
        let mut sinks = self.sinks.lock().unwrap_or_else(PoisonError::into_inner);
        sinks.retain(|(_, sink)| sink.strong_count() > 0);
        let own = sinks.iter().any(|(thread, _)| *thread == Some(here));
        for (thread, sink) in sinks.iter() {
            let listens = if own { *thread == Some(here) } else { true };
            if let (true, Some(sink)) = (listens, sink.upgrade()) {
                sink.add(message);
            }
        }
    }
}

/// The shared test devices, hardware (index 0) and software (index 1), opened on first use and
/// never closed (the process ends with them), and how many times each was opened.
#[cfg(any(test, feature = "test-device"))]
static SHARED: [Mutex<(Option<Gpu>, usize)>; 2] = [Mutex::new((None, 0)), Mutex::new((None, 0))];

/// Process-wide gate around opening and closing devices (L-rhi-06). The native libraries under
/// the graphics library are process-wide themselves (the Vulkan loader and the layers it injects,
/// the DirectX 12 debug layer, the DXBC-to-DXIL converter of the software adapter), and several
/// threads opening and closing devices at once crashed inside them with an access violation (a
/// test binary whose tests each open a device). The gate models that process-wide resource; it
/// holds no data, and it is held only while a device opens or closes, never while it is used.
pub(crate) static LIFETIME: Gate = Gate::new();

/// A lock whose turn can move between threads (a `MutexGuard` cannot be sent, and `Gpu` is).
pub(crate) struct Gate {
    busy: Mutex<bool>,
    freed: Condvar,
}

impl Gate {
    const fn new() -> Self {
        Self {
            busy: Mutex::new(false),
            freed: Condvar::new(),
        }
    }

    /// Waits until no other thread opens or closes a device, then takes the turn.
    pub(crate) fn enter(&'static self) -> Turn {
        let mut busy = self.busy.lock().unwrap_or_else(PoisonError::into_inner);
        while *busy {
            busy = self
                .freed
                .wait(busy)
                .unwrap_or_else(PoisonError::into_inner);
        }
        *busy = true;
        Turn(self)
    }
}

/// The turn of one thread at the gate; dropping it lets the next thread in.
pub(crate) struct Turn(&'static Gate);

impl Drop for Turn {
    fn drop(&mut self) {
        *self.0.busy.lock().unwrap_or_else(PoisonError::into_inner) = false;
        self.0.freed.notify_one();
    }
}

impl Gpu {
    /// Creates a device without a window (tests, tools, offscreen rendering). Prefers a
    /// high-performance adapter and falls back to a software one.
    ///
    /// # Errors
    /// `ATL-RHI-0001` if there is no adapter and `ATL-RHI-0002` if the device cannot be created.
    pub fn headless() -> Result<Self> {
        Self::without_window(false)
    }

    /// Creates a device on the **software** adapter (on Windows, the DirectX 12 reference
    /// rasteriser WARP), ignoring any graphics card. It is a second, independent implementation
    /// of the graphics API: rendering the same scene on it and on the hardware shows how much of
    /// an image depends on the driver. It is slow; use it in tests, not in programs: the cards it
    /// passes over stay open until the process ends (L-rhi-13).
    ///
    /// # Errors
    /// `ATL-RHI-0001` if the machine has no software adapter and `ATL-RHI-0002` if the device
    /// cannot be created.
    pub fn headless_software() -> Result<Self> {
        Self::without_window(true)
    }

    fn without_window(software: bool) -> Result<Self> {
        let turn = LIFETIME.enter();
        in_turn(&rounds(software), |backends, want| {
            let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
            descriptor.backends = backends;
            let instance = wgpu::Instance::new(descriptor);
            Self::with_instance(&turn, &instance, None, want).map(|(gpu, _adapter)| gpu)
        })
    }

    /// Opens the device; the caller holds the turn at the gate (`_turn`) until the instance and
    /// the adapters it does not keep have dropped.
    pub(crate) fn with_instance(
        _turn: &Turn,
        instance: &wgpu::Instance,
        compatible_surface: Option<&wgpu::Surface<'_>>,
        want: Want,
    ) -> Result<(Self, wgpu::Adapter)> {
        let (adapter, others) = choose(instance, compatible_surface, want)?;
        // Timestamp queries are optional: asked for when the adapter has them.
        let timestamps = adapter.features().contains(wgpu::Features::TIMESTAMP_QUERY);
        // The adapter's own format features (2 and 8 samples per pixel where it has them) are
        // asked for when it offers them; without them only the WebGPU core formats hold.
        let adapter_specific = adapter
            .features()
            .contains(wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES);
        let mut required_features = wgpu::Features::empty();
        if timestamps {
            required_features |= wgpu::Features::TIMESTAMP_QUERY;
        }
        if adapter_specific {
            required_features |= wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES;
        }
        // Default limits, with the texture side raised to what the adapter reaches, capped
        // (gpu-interface-v1 section 5.2). Never below the default: an adapter under it fails
        // the device request as before.
        let adapter_texture_side = adapter.limits().max_texture_dimension_2d;
        let defaults = wgpu::Limits::default();
        let required_limits = wgpu::Limits {
            max_texture_dimension_2d: adapter_texture_side
                .min(TEXTURE_SIDE_CAP)
                .max(defaults.max_texture_dimension_2d),
            ..defaults
        };
        let (device, queue) = request_device(&adapter, required_features, required_limits)?;
        let details = adapter.get_info();
        let info = AdapterInfo {
            name: details.name,
            backend: format!("{:?}", details.backend),
            kind: match details.device_type {
                wgpu::DeviceType::DiscreteGpu => DeviceKind::Discrete,
                wgpu::DeviceType::IntegratedGpu => DeviceKind::Integrated,
                wgpu::DeviceType::VirtualGpu => DeviceKind::Virtual,
                wgpu::DeviceType::Cpu => DeviceKind::Software,
                wgpu::DeviceType::Other => DeviceKind::Other,
            },
        };
        let caps = Capabilities {
            adapter: info.clone(),
            limits: limits_of(&device.limits()),
            features: Features {
                timestamps,
                vertex_storage: adapter
                    .get_downlevel_capabilities()
                    .flags
                    .contains(wgpu::DownlevelFlags::VERTEX_STORAGE),
            },
            formats: TextureFormat::ALL
                .iter()
                .map(|f| (*f, format_caps(&adapter, *f, adapter_specific)))
                .collect(),
        };
        let errors = GpuErrors::default();
        let routes = Arc::new(Routes::default());
        routes.add(None, &errors);
        let lost = Arc::new(Mutex::new(None));
        let (handler, gone) = (Arc::clone(&routes), Arc::clone(&lost));
        device.on_uncaptured_error(Arc::new(move |error: wgpu::Error| {
            // What a device refuses after it was lost follows from the loss, which has its own
            // code: counted, it would end a run that went on (gpu-interface-v1 section 16.1).
            if !is_lost(&gone) {
                handler.deliver(&error.to_string());
            }
        }));
        let record = Arc::clone(&lost);
        device.set_device_lost_callback(move |reason, message| {
            let mut lost = record.lock().unwrap_or_else(PoisonError::into_inner);
            lost.get_or_insert(lost_reason(reason, &message));
        });
        Ok((
            Self {
                device,
                queue,
                info,
                errors,
                routes,
                lost,
                shared: false,
                timestamps,
                adapter_texture_side,
                caps,
                pipelines: (details.backend == wgpu::Backend::Dx12)
                    .then(|| Arc::new(Mutex::new(()))),
                #[cfg(any(test, feature = "test-device"))]
                refuse_pipelines: Mutex::default(),
                others: Arc::new(others),
                closing: None,
            },
            adapter,
        ))
    }

    /// Creates a device that can draw into a window, together with the window's surface.
    ///
    /// `size` is the drawable size in physical pixels. The window value is kept alive by the
    /// surface; pass a cheap clone (the platform `Window` is one).
    ///
    /// # Errors
    /// `ATL-RHI-0006` if the surface cannot be created or is not usable, `ATL-RHI-0001` and
    /// `ATL-RHI-0002` if there is no adapter or device.
    pub fn for_window<W>(
        window: W,
        size: (u32, u32),
        present: PresentMode,
    ) -> Result<(Self, Surface)>
    where
        W: HasWindowHandle + HasDisplayHandle + std::fmt::Debug + Clone + Send + Sync + 'static,
    {
        let (gpu, surface) = {
            let turn = LIFETIME.enter();
            in_turn(&rounds(false), |backends, want| {
                let instance = instance_for(&window, backends);
                let surface = instance
                    .create_surface(window.clone())
                    .map_err(|e| err!(SURFACE_FAILED, reason = e))?;
                let (gpu, adapter) = Self::with_instance(&turn, &instance, Some(&surface), want)?;
                // A lost surface is made again from the same instance and window (L-rhi-08).
                let (again, window) = (instance.clone(), window.clone());
                let remake: crate::surface::Remake = Box::new(move || {
                    again
                        .create_surface(window.clone())
                        .map(|surface| Box::new(surface) as Box<dyn crate::surface::Images>)
                        .map_err(|e| err!(SURFACE_FAILED, reason = e))
                });
                let surface = Surface::new((surface, remake), &adapter, size, present);
                Ok((gpu, surface))
            })?
        };
        // Outside the turn: on an error the device drops here, and its drop takes the turn.
        Ok((gpu, surface?))
    }

    /// A handle to the test binary's shared hardware device (the device [`Gpu::headless`] picks),
    /// opened on the first call and kept until the process ends: a test binary opens one device
    /// instead of one per test (L-rhi-06 made opening serial). The handle sees only the errors
    /// made on its own thread ([`Gpu::take_errors`]); dropping it closes nothing. Only with the
    /// `test-device` feature.
    ///
    /// # Errors
    /// As [`Gpu::headless`]; a failed open is tried again on the next call.
    #[cfg(any(test, feature = "test-device"))]
    pub fn shared_headless() -> Result<Self> {
        Self::shared(false)
    }

    /// A handle to the test binary's shared **software** device (the device
    /// [`Gpu::headless_software`] picks), as [`Gpu::shared_headless`].
    ///
    /// # Errors
    /// As [`Gpu::headless_software`]; a failed open is tried again on the next call.
    #[cfg(any(test, feature = "test-device"))]
    pub fn shared_headless_software() -> Result<Self> {
        Self::shared(true)
    }

    #[cfg(any(test, feature = "test-device"))]
    fn shared(software: bool) -> Result<Self> {
        let mut slot = SHARED[usize::from(software)]
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(gpu) = &slot.0 {
            return Ok(gpu.handle());
        }
        let gpu = if software {
            Self::headless_software()?
        } else {
            Self::headless()?
        };
        // The opener's own sink would collect every orphan error for the life of the process.
        gpu.routes.clear();
        let handle = gpu.handle();
        *slot = (Some(gpu), slot.1 + 1);
        Ok(handle)
    }

    /// A new value on the same device with its own error sink, listening on this thread.
    #[cfg(any(test, feature = "test-device"))]
    fn handle(&self) -> Self {
        let errors = GpuErrors::default();
        self.routes.add(Some(thread::current().id()), &errors);
        self.another(errors, true)
    }

    /// A value on the same device for work on another thread: a pipeline made or a picture drawn
    /// there does not hold the thread that shows frames. What it makes is used with this one too,
    /// and its errors are this one's ([`Gpu::take_errors`]). The device closes with the last of
    /// them, in whatever order they go.
    #[must_use]
    pub fn for_worker(&self) -> Self {
        self.another(self.errors.clone(), self.shared)
    }

    /// What names the device: equal for every value on it, and never for a device made later.
    #[must_use]
    pub fn device_id(&self) -> DeviceId {
        DeviceId(Arc::downgrade(&self.lost))
    }

    /// Another value on the device.
    fn another(&self, errors: GpuErrors, shared: bool) -> Self {
        Self {
            device: self.device.clone(),
            queue: self.queue.clone(),
            info: self.info.clone(),
            errors,
            routes: Arc::clone(&self.routes),
            lost: Arc::clone(&self.lost),
            shared,
            timestamps: self.timestamps,
            adapter_texture_side: self.adapter_texture_side,
            caps: self.caps.clone(),
            pipelines: self.pipelines.clone(),
            #[cfg(any(test, feature = "test-device"))]
            refuse_pipelines: Mutex::default(),
            others: Arc::clone(&self.others),
            closing: None,
        }
    }

    /// The turn to make a pipeline; hold it around every pipeline creation of the library.
    ///
    /// On DirectX 12 the library (`wgpu-hal` up to 30.0.2) keeps the compiled shaders of a device
    /// in a cache and hands out clones of the compiler's blobs, and `d3dcompiler_47` counts the
    /// references of a blob without atomics. Two threads that make pipelines from one shader lose
    /// a count, the blob is freed while the cache holds it, and the heap is corrupted (L-test-12,
    /// gfx-rs/wgpu 10547, fixed in 31.0.0: this turn goes away with that version). Every count
    /// changes inside the creation call, so one at a time per device is enough. The other
    /// backends have no such cache and take no turn.
    pub(crate) fn pipeline_turn(&self) -> Option<MutexGuard<'_, ()>> {
        self.pipelines
            .as_ref()
            .map(|turn| turn.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Runs `work` and catches the first error it makes on this thread, which then is not one of
    /// the device's errors ([`Gpu::take_errors`]). A lost device is not an error here: it is
    /// [`Gpu::lost`] when `work` ends.
    pub(crate) fn caught<T>(&self, work: impl FnOnce() -> T) -> (T, Option<wgpu::Error>) {
        use wgpu::ErrorFilter as Filter;
        let scopes = [Filter::Validation, Filter::OutOfMemory, Filter::Internal]
            .map(|filter| self.device.push_error_scope(filter));
        let done = work();
        // The last one pushed goes first.
        let error = scopes.into_iter().rev().fold(None, |error, scope| {
            pollster::block_on(scope.pop()).or(error)
        });
        (done, error)
    }

    /// The pipeline `label` made by `work`.
    ///
    /// # Errors
    /// `ATL-RHI-0011` when the device refused it: the description is wrong, or the driver could
    /// not build it.
    pub(crate) fn pipeline<T>(&self, label: &str, work: impl FnOnce() -> T) -> Result<T> {
        let (made, error) = self.caught(work);
        #[cfg(any(test, feature = "test-device"))]
        let error = if self.refuses(label) {
            Some(wgpu::Error::Internal {
                source: "injected".into(),
                description: "a test refused the pipeline".to_owned(),
            })
        } else {
            error
        };
        match error {
            Some(error) => Err(err!(PIPELINE_FAILED, label = label, reason = error)),
            None => Ok(made),
        }
    }

    #[cfg(any(test, feature = "test-device"))]
    fn refuses(&self, label: &str) -> bool {
        let mut parts = self
            .refuse_pipelines
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let refused = parts
            .iter_mut()
            .find(|(part, left)| *left > 0 && label.contains(part.as_str()));
        refused.is_some_and(|(_, left)| {
            *left -= 1;
            true
        })
    }

    /// Refuses every pipeline made through this value from now on, as a driver that cannot build
    /// them does.
    #[cfg(any(test, feature = "test-device"))]
    pub fn inject_pipeline_failure(&self) {
        self.inject_pipeline_failure_of("", u32::MAX);
    }

    /// Refuses the next `times` pipelines whose label holds `part`.
    #[cfg(any(test, feature = "test-device"))]
    pub fn inject_pipeline_failure_of(&self, part: &str, times: u32) {
        self.refuse_pipelines
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((part.to_owned(), times));
    }

    /// Says from now on, through this value, that the vertex stage reads no storage buffer, as
    /// the device of an old phone does.
    #[cfg(any(test, feature = "test-device"))]
    pub fn inject_no_vertex_storage(&mut self) {
        self.caps.features.vertex_storage = false;
    }

    /// Returns the selected adapter.
    #[must_use]
    pub fn adapter_info(&self) -> &AdapterInfo {
        &self.info
    }

    /// The capability record of the device: its limits as created, its optional features and
    /// what each texture format can do on it.
    #[must_use]
    pub fn capabilities(&self) -> &Capabilities {
        &self.caps
    }

    /// The largest width or height of a 2D texture on this device: the adapter's maximum, capped
    /// at [`TEXTURE_SIDE_CAP`].
    #[must_use]
    pub fn max_texture_side(&self) -> u32 {
        self.device.limits().max_texture_dimension_2d
    }

    /// The largest 2D texture side the adapter itself supports (what the device could ask for
    /// without the cap).
    #[must_use]
    pub fn adapter_max_texture_side(&self) -> u32 {
        self.adapter_texture_side
    }

    /// Why the device was lost (a driver reset or update, a removed or switched graphics card),
    /// once the graphics library reported it; `None` while it works. A lost device stays lost:
    /// make a new one and upload everything again (L-rhi-08).
    #[must_use]
    pub fn lost(&self) -> Option<String> {
        self.lost
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Checks that the device is not lost.
    ///
    /// # Errors
    /// `ATL-RHI-0010` with the reason once the device is lost.
    pub fn check_device(&self) -> Result<()> {
        match self.lost() {
            Some(reason) => Err(err!(DEVICE_LOST, reason = reason)),
            None => Ok(()),
        }
    }

    /// Loses the device on purpose, as a driver reset would: the graphics library destroys it
    /// and its device-lost callback runs, so [`Gpu::lost`] and every later call see the loss.
    /// The recovery tests and the Studio's `lose-device` script statement use it.
    ///
    /// # Errors
    /// `ATL-RHI-0009` on a handle to the shared test device, which every other test still uses.
    pub fn inject_loss(&self) -> Result<()> {
        if self.shared {
            return Err(err!(
                crate::errors::UNSUPPORTED,
                what = "inject_loss",
                detail = "the shared test device cannot be lost; open a device of its own"
            ));
        }
        self.device.destroy();
        // The library calls the callback once the queue is empty, from its poll.
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        let mut lost = self.lost.lock().unwrap_or_else(PoisonError::into_inner);
        lost.get_or_insert_with(|| lost_reason(wgpu::DeviceLostReason::Destroyed, "injected"));
        Ok(())
    }

    /// Returns and clears the validation errors the graphics API reported since the last call,
    /// each different one once, with its count when it came more than once ([`GpuError::text`]).
    /// Tests assert this is empty ("GPU validation clean").
    pub fn take_errors(&self) -> Vec<String> {
        self.errors.take().iter().map(GpuError::text).collect()
    }

    /// The errors of this device as they come, to say them while a program runs
    /// ([`GpuErrors::due`]) and after the device is gone.
    #[must_use]
    pub fn errors(&self) -> GpuErrors {
        self.errors.clone()
    }

    /// Sends this device's errors to `errors` from now on, with the ones it has already: a device
    /// made again after a loss goes on with the counts of the one before it.
    pub fn send_errors_to(&mut self, errors: &GpuErrors) {
        self.routes.swap(&self.errors, errors);
        errors.absorb(&self.errors);
        self.errors = errors.clone();
    }

    /// Copies a buffer to the CPU and waits for it.
    ///
    /// # Errors
    /// `ATL-RHI-0004` if the buffer cannot be mapped.
    pub fn read_buffer(&self, buffer: &Buffer) -> Result<Vec<u8>> {
        let mut bytes = self.read_raw(&buffer.inner, buffer.padded_size())?;
        bytes.truncate(usize::try_from(buffer.size()).unwrap_or(usize::MAX));
        Ok(bytes)
    }

    /// Copies `size` bytes (a multiple of 4) of a GPU buffer into a mappable staging buffer and
    /// reads them.
    pub(crate) fn read_raw(&self, source: &wgpu::Buffer, size: u64) -> Result<Vec<u8>> {
        let staging = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        encoder.copy_buffer_to_buffer(source, 0, &staging, 0, size);
        self.queue.submit(Some(encoder.finish()));
        self.map_and_copy(&staging)
    }

    /// Maps a staging buffer, waits for the GPU and returns its contents.
    pub(crate) fn map_and_copy(&self, staging: &wgpu::Buffer) -> Result<Vec<u8>> {
        self.check_device()?;
        self.map_inner(staging).map_err(|error| match self.lost() {
            Some(reason) => err!(DEVICE_LOST, reason = reason),
            None => error,
        })
    }

    fn map_inner(&self, staging: &wgpu::Buffer) -> Result<Vec<u8>> {
        let (sender, receiver) = std::sync::mpsc::channel();
        staging
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                let _ = sender.send(result);
            });
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| err!(READBACK_FAILED, reason = e))?;
        receiver
            .recv()
            .map_err(|e| err!(READBACK_FAILED, reason = e))?
            .map_err(|e| err!(READBACK_FAILED, reason = e))?;
        let bytes = staging
            .slice(..)
            .get_mapped_range()
            .map_err(|e| err!(READBACK_FAILED, reason = e))?
            .to_vec();
        staging.unmap();
        Ok(bytes)
    }
}

/// A device of `adapter` with exactly these features and limits.
///
/// # Errors
/// `ATL-RHI-0002`, naming what is missing, when the adapter is below them.
pub(crate) fn request_device(
    adapter: &wgpu::Adapter,
    required_features: wgpu::Features,
    required_limits: wgpu::Limits,
) -> Result<(wgpu::Device, wgpu::Queue)> {
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_features,
        required_limits,
        ..Default::default()
    }))
    .map_err(|e| err!(DEVICE_REQUEST_FAILED, reason = e))
}

/// Whether the device-lost callback ran.
fn is_lost(lost: &Mutex<Option<String>>) -> bool {
    lost.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .is_some()
}

/// The reason line of a lost device: the library's message, or its reason when it gives none.
fn lost_reason(reason: wgpu::DeviceLostReason, message: &str) -> String {
    let kind = match reason {
        wgpu::DeviceLostReason::Destroyed => "the device was destroyed",
        wgpu::DeviceLostReason::Unknown => "the driver lost the device",
    };
    if message.is_empty() {
        kind.to_string()
    } else {
        format!("{kind} ({message})")
    }
}

/// How many times the shared test device of a kind was opened in this process.
#[cfg(test)]
pub(crate) fn shared_openings(software: bool) -> usize {
    SHARED[usize::from(software)]
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .1
}

/// True when two values use the same device (they share its error routes).
#[cfg(test)]
pub(crate) fn same_device(a: &Gpu, b: &Gpu) -> bool {
    Arc::ptr_eq(&a.routes, &b.routes)
}

#[cfg(test)]
impl Gpu {
    /// The adapters this device was not opened on.
    pub(crate) fn passed_over(&self) -> &[wgpu::Adapter] {
        &self.others
    }
}
