//! Which adapter a device is opened on, and that no card is let go while its driver still starts
//! (L-rhi-13).

use std::cell::RefCell;
use std::process::Command;
use std::sync::Arc;

use atlas_core::{err, Result};
use raw_window_handle::{DisplayHandle, HandleError, HasDisplayHandle};
use wgpu::{Backends, DeviceType as Kind};

use crate::adapter::{best, choose, hardware_held, held, in_turn, instance_for, rounds, Want};
use crate::errors::NO_ADAPTER;
use crate::gpu::LIFETIME;
use crate::{DeviceKind, Gpu};

#[test]
fn the_rounds_stop_at_the_first_that_opens() {
    let asked = RefCell::new(Vec::new());
    let two = [
        (Backends::VULKAN, Want::Discrete),
        (Backends::all(), Want::Any),
    ];
    let open = |good: Backends| {
        asked.borrow_mut().clear();
        in_turn(&two, |backends, want| -> Result<Want> {
            asked.borrow_mut().push(backends);
            if backends == good {
                Ok(want)
            } else {
                Err(err!(NO_ADAPTER, reason = format!("{want:?}")))
            }
        })
    };
    assert_eq!(open(Backends::VULKAN).unwrap(), Want::Discrete);
    assert_eq!(*asked.borrow(), [Backends::VULKAN], "nothing else starts");
    assert_eq!(open(Backends::all()).unwrap(), Want::Any);
    assert_eq!(*asked.borrow(), [Backends::VULKAN, Backends::all()]);
    // The last round says why there is no device.
    let error = open(Backends::GL).unwrap_err();
    assert!(error.to_string().contains("Any"), "{error}");
}

#[test]
fn a_window_device_asks_vulkan_alone_before_directx() {
    let last = |software| *rounds(software).last().unwrap();
    assert_eq!(last(false), (Backends::all(), Want::Any));
    assert_eq!(last(true).1, Want::Software);
    if cfg!(windows) {
        let alone = (Backends::VULKAN, Want::Discrete);
        assert_eq!(rounds(false)[0] == alone, cfg!(feature = "vulkan"));
        assert_eq!(rounds(true), [(Backends::DX12, Want::Software)]);
    }
}

#[test]
fn the_adapter_taken_is_the_one_the_library_would_take() {
    let all = [Kind::Cpu, Kind::IntegratedGpu, Kind::DiscreteGpu];
    assert_eq!(best(all, Want::Any), Some(2));
    assert_eq!(best(all, Want::Software), Some(0));
    assert_eq!(best(all, Want::Discrete), Some(2));
    // The first of two alike: Vulkan is listed before DirectX 12.
    assert_eq!(best([Kind::DiscreteGpu; 2], Want::Any), Some(0));
    assert_eq!(best([Kind::VirtualGpu, Kind::Other], Want::Any), Some(1));
    assert_eq!(best([Kind::Cpu, Kind::VirtualGpu], Want::Any), Some(1));
    assert_eq!(best([Kind::Cpu], Want::Any), Some(0), "software last");
    assert_eq!(best([Kind::Cpu, Kind::IntegratedGpu], Want::Discrete), None);
    assert_eq!(best([Kind::DiscreteGpu], Want::Software), None);
    assert_eq!(best([], Want::Any), None);
}

/// Listing the adapters opens a DirectX 12 device on every card; its driver reads a device let go
/// before the driver's own threads ran. So a card a software device passed over stays open.
#[test]
fn a_software_device_never_lets_the_card_go() {
    let Ok(gpu) = Gpu::headless_software() else {
        return;
    };
    drop(gpu);
    if !cfg!(windows) {
        return;
    }
    let _turn = LIFETIME.enter();
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    descriptor.backends = Backends::DX12;
    let instance = wgpu::Instance::new(descriptor);
    let listed = pollster::block_on(instance.enumerate_adapters(Backends::DX12));
    let cards = |adapters: &[wgpu::Adapter]| {
        let infos = adapters.iter().map(wgpu::Adapter::get_info);
        let cards = infos.filter(|i| i.device_type != Kind::Cpu);
        cards.map(|i| i.name).collect::<Vec<_>>()
    };
    assert_eq!(cards(held()), cards(&listed));
}

#[test]
fn a_card_with_vulkan_is_opened_without_a_directx_device() {
    let Ok(gpu) = Gpu::headless() else { return };
    let info = gpu.adapter_info();
    if info.kind != DeviceKind::Discrete || info.backend != "Vulkan" {
        return;
    }
    let mut others = gpu.passed_over().iter().map(wgpu::Adapter::get_info);
    assert!(others.all(|i| i.backend == wgpu::Backend::Vulkan));
}

/// Whether this process is a new one that runs only the test `name`; the first call starts it and
/// waits for it. What the process holds is set once, by whichever test opens a device first.
fn alone(name: &str) -> bool {
    // fixed: only this file reads it
    const MARK: &str = "ATLAS_RHI_ALONE";
    if std::env::var_os(MARK).is_some() {
        return true;
    }
    let name = format!("adapter_tests::{name}");
    let out = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &name, "--nocapture"])
        .env(MARK, "1")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{text}");
    assert!(text.contains("1 passed"), "{text}");
    false
}

/// A window that only counts who holds it.
#[derive(Clone, Debug)]
struct Counted(Arc<()>);

impl HasDisplayHandle for Counted {
    fn display_handle(&self) -> std::result::Result<DisplayHandle<'_>, HandleError> {
        Ok(DisplayHandle::windows())
    }
}

/// The instance is kept for the whole process, the window it was made for is not: a program that
/// lets its window go closes it.
#[test]
fn a_window_is_let_go_with_its_device() {
    if !alone("a_window_is_let_go_with_its_device") {
        return;
    }
    let window = Counted(Arc::new(()));
    {
        let _turn = LIFETIME.enter();
        let instance = instance_for(&window, rounds(false)[0].0);
        if choose(&instance, None, Want::Any).is_err() {
            return;
        }
    }
    assert_eq!(hardware_held(), cfg!(windows));
    assert_eq!(Arc::strong_count(&window.0), 1, "the process holds it");
}

/// The cards are listed, so opened, before it is known that none will do.
#[test]
fn a_software_device_that_is_not_found_lets_no_card_go() {
    if !cfg!(windows) || !alone("a_software_device_that_is_not_found_lets_no_card_go") {
        return;
    }
    let _turn = LIFETIME.enter();
    // Vulkan has the cards and, on most machines, no software adapter.
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
    descriptor.backends = Backends::VULKAN;
    let instance = wgpu::Instance::new(descriptor);
    let listed = pollster::block_on(instance.enumerate_adapters(Backends::VULKAN));
    if choose(&instance, None, Want::Software).is_ok() {
        return;
    }
    assert_eq!(held().len(), listed.len());
}
