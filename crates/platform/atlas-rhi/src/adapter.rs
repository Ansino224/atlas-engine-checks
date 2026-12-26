//! Which adapter a device is opened on, and what becomes of the ones passed over.
//!
//! To list the DirectX 12 adapters the graphics library opens a device on each and closes those
//! not taken at once. The driver of an NVIDIA card (seen with one version, 2026-12-22) starts
//! threads with its device and does not wait for them when the device closes: one that had not
//! run yet reads freed memory, and the process ends with an access violation (L-rhi-13). So a
//! program does not start DirectX 12 when Vulkan has the card, and what is passed over stays
//! open: as long as the device, or for the whole process beside a software device.

use std::sync::OnceLock;

use atlas_core::{err, Result};
use raw_window_handle::{DisplayHandle, HandleError, HasDisplayHandle};
use wgpu::{Backends, DeviceType};

use crate::errors::NO_ADAPTER;

/// The adapters that will do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Want {
    /// A graphics card of its own.
    Discrete,
    /// The fastest there is, a software one last.
    Any,
    /// A software one.
    Software,
}

/// The backends to start and what to take from them, in turn, until a device opens.
pub(crate) fn rounds(software: bool) -> Vec<(Backends, Want)> {
    match software {
        // On Windows the software adapter is WARP, a DirectX 12 adapter: Vulkan (its loader and
        // the overlay layers it injects) is not started for an adapter it never has.
        true if cfg!(windows) => vec![(Backends::DX12, Want::Software)],
        true => vec![(Backends::all(), Want::Software)],
        // Vulkan comes first in the full list too, so its card is the one that would be taken.
        false if cfg!(all(windows, feature = "vulkan")) => vec![
            (Backends::VULKAN, Want::Discrete),
            (Backends::all(), Want::Any),
        ],
        false => vec![(Backends::all(), Want::Any)],
    }
}

/// What `open` gives for the first round that works.
///
/// # Errors
/// The error of the last round.
pub(crate) fn in_turn<T>(
    rounds: &[(Backends, Want)],
    open: impl Fn(Backends, Want) -> Result<T>,
) -> Result<T> {
    let mut last = Err(err!(NO_ADAPTER, reason = "no backend to ask"));
    for (backends, want) in rounds {
        last = open(*backends, *want);
        if last.is_ok() {
            break;
        }
    }
    last
}

/// The display of every window on Windows, which has no value of its own.
#[derive(Debug)]
struct WindowsDisplay;

impl HasDisplayHandle for WindowsDisplay {
    fn display_handle(&self) -> std::result::Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::windows())
    }
}

/// The instance a device for `window` is opened from. An instance keeps what gives it its
/// display. On Windows that is not the window: the instance may be [`HELD`], and the window must
/// close when the program lets it go. Elsewhere it is, and no instance is held.
pub(crate) fn instance_for<W>(window: &W, backends: Backends) -> wgpu::Instance
where
    W: HasDisplayHandle + std::fmt::Debug + Clone + Send + Sync + 'static,
{
    let mut descriptor = if cfg!(windows) {
        wgpu::InstanceDescriptor::new_with_display_handle(Box::new(WindowsDisplay))
    } else {
        wgpu::InstanceDescriptor::new_with_display_handle(Box::new(window.clone()))
    };
    descriptor.backends = backends;
    wgpu::Instance::new(descriptor)
}

/// The place of the adapter to take: the fastest kind wanted, the first of equals.
pub(crate) fn best(kinds: impl IntoIterator<Item = DeviceType>, want: Want) -> Option<usize> {
    let rank = |kind| match kind {
        DeviceType::DiscreteGpu => 0,
        DeviceType::IntegratedGpu => 1,
        DeviceType::Other => 2,
        DeviceType::VirtualGpu => 3,
        DeviceType::Cpu => 4,
    };
    kinds
        .into_iter()
        .enumerate()
        .filter(|(_, kind)| match want {
            Want::Discrete => *kind == DeviceType::DiscreteGpu,
            Want::Any => true,
            Want::Software => *kind == DeviceType::Cpu,
        })
        .min_by_key(|(_, kind)| rank(*kind))
        .map(|(place, _)| place)
}

/// The adapter of `instance` to open, and the ones passed over: keep those open.
///
/// # Errors
/// `ATL-RHI-0001` when none will do, naming what there is.
pub(crate) fn choose(
    instance: &wgpu::Instance,
    surface: Option<&wgpu::Surface<'_>>,
    want: Want,
) -> Result<(wgpu::Adapter, Vec<wgpu::Adapter>)> {
    let (mut fit, mut others): (Vec<_>, Vec<_>) =
        pollster::block_on(instance.enumerate_adapters(Backends::all()))
            .into_iter()
            .partition(|a| surface.is_none_or(|s| a.is_surface_supported(s)));
    let found = best(fit.iter().map(|a| a.get_info().device_type), want);
    let taken = found.map(|place| fit.remove(place));
    others.append(&mut fit);
    let names: Vec<_> = others.iter().map(|a| a.get_info().name).collect();
    // Kept when none will do as well: listing them has started their drivers.
    others = keep(instance, others, want);
    let reason = || format!("no adapter will do ({want:?}); found: {names:?}");
    let adapter = taken.ok_or_else(|| err!(NO_ADAPTER, reason = reason()))?;
    Ok((adapter, others))
}

/// The first instance that listed adapters for hardware (index 0) and for software (index 1),
/// open until the process ends, with the adapters the software one passed over. They stand for
/// what the process has once, the driver of each card, as the gate of `gpu.rs` does.
///
/// The hardware instance is held for the Vulkan driver of NVIDIA: when the last instance closes,
/// the Vulkan loader unloads that driver, and with a processor so busy that the driver's threads
/// had not ended the process crashed in it (`nvoglv64.dll`, 5 runs of 5; none of 15 while one
/// instance stayed open). Windows only: neither crash was seen elsewhere, and there the instance
/// keeps the window ([`instance_for`]).
static HELD: [OnceLock<(wgpu::Instance, Vec<wgpu::Adapter>)>; 2] =
    [OnceLock::new(), OnceLock::new()];

/// Keeps `instance` for good when it is the first of its kind; gives back the adapters not kept.
/// The same card is the same device while it is open, so the first list is enough. A hardware
/// device keeps its own: a card lost and still held could not be opened again (L-rhi-08), so
/// those are let go when no device opens (L-rhi-14).
fn keep(instance: &wgpu::Instance, others: Vec<wgpu::Adapter>, want: Want) -> Vec<wgpu::Adapter> {
    if !cfg!(windows) {
        return others;
    }
    let software = want == Want::Software;
    let (kept, back) = if software {
        (others, Vec::new())
    } else {
        (Vec::new(), others)
    };
    match HELD[usize::from(software)].set((instance.clone(), kept)) {
        Err((_, kept)) if software => kept,
        Ok(()) | Err(_) => back,
    }
}

/// Whether the instance of a hardware device is kept for good.
#[cfg(test)]
pub(crate) fn hardware_held() -> bool {
    HELD[0].get().is_some()
}

/// The adapters kept for good.
#[cfg(test)]
pub(crate) fn held() -> &'static [wgpu::Adapter] {
    HELD[1]
        .get()
        .map_or(&[], |(_, adapters)| adapters.as_slice())
}
