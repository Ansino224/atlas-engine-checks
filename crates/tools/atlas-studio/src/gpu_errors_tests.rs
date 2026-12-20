//! GPU errors in the Console (GI-15): an error of the Studio's own device is one row with its
//! count, in the person's language where the text is the Studio's, and so is one a run says.

use atlas_core::Severity;
use atlas_rhi::{BufferUsage, Gpu, GpuErrors, GPU_ERRORS_KEPT};

use crate::gpu_errors::{counted, report};
use crate::panels::console;
use crate::play::PlayOutput;
use crate::session::ThemeChoice;
use crate::strings::Lang;
use crate::studio_support::{Rig, SCENE};

fn rig(test: &str, lang: Lang) -> Rig {
    Rig::with(test, SCENE, (1600, 900), lang, ThemeChoice::Dark)
}

fn gpu() -> Option<Gpu> {
    Gpu::shared_headless_software()
        .inspect_err(|e| eprintln!("skipping GPU test: {e}"))
        .ok()
}

/// A call the graphics library refuses: an offset that is not a multiple of 4.
fn bad_call(gpu: &Gpu) {
    let buffer = gpu.create_buffer_with("probe", BufferUsage::UNIFORM, &[0; 16]);
    gpu.write_buffer(&buffer, 2, &[1, 2, 3, 4]);
}

/// The window's frame: what it reports, then the interface.
fn frame(r: &mut Rig, errors: &GpuErrors) {
    report(r.s.app_mut().shared_mut(), &mut Vec::new(), errors);
    r.settle();
}

/// The rows of the Console.
fn rows(r: &Rig) -> usize {
    let content = r.panel(console::ID).expect("the console");
    let list = r.under(content, &[console::LIST]);
    list.map_or(0, |list| r.tree().children(list).count())
}

#[test]
fn the_studio_console_shows_a_gpu_error_once() {
    let Some(gpu) = gpu() else { return };
    let mut r = rig("gpu-errors-once", Lang::En);
    let errors = gpu.errors();
    for _ in 0..1000 {
        bad_call(&gpu);
        report(r.s.app_mut().shared_mut(), &mut Vec::new(), &errors);
    }
    frame(&mut r, &errors);
    assert_eq!(rows(&r), 1);
    let kept = &r.studio().shared().diagnostics;
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(
        (kept[0].code.as_str(), kept[0].count),
        ("ATL-RHI-0005", 1000)
    );
    assert_eq!(kept[0].level, Severity::Error);
    assert!(!kept[0].message.contains("times)"), "{kept:?}");
    assert!(kept[0].fix.is_some());
}

#[test]
fn a_frame_with_no_gpu_error_changes_nothing() {
    let mut r = rig("gpu-errors-none", Lang::En);
    r.settle();
    r.s.app_mut().shared_mut().changed = false;
    let shared = r.s.app_mut().shared_mut();
    report(shared, &mut Vec::new(), &GpuErrors::default());
    assert!(!shared.changed && shared.diagnostics.is_empty());
}

#[test]
fn the_errors_past_the_kept_ones_are_one_row_in_the_persons_language() {
    let Some(gpu) = gpu() else { return };
    for (lang, text) in [
        (Lang::En, "Other GPU errors"),
        (Lang::Es, "Otros errores de la GPU"),
    ] {
        let mut r = rig("gpu-errors-others", lang);
        let errors = gpu.errors();
        let buffer = gpu.create_buffer_with("probe", BufferUsage::UNIFORM, &[0; 16]);
        for i in 0..GPU_ERRORS_KEPT as u64 + 7 {
            // Each past the end at a place of its own, which its text names.
            gpu.write_buffer(&buffer, 16 + 4 * i, &[0; 4]);
        }
        frame(&mut r, &errors);
        let kept = &r.studio().shared().diagnostics;
        let last = kept.last().expect("a row");
        assert_eq!((last.message.as_str(), last.count), (text, 7));
        let _ = errors.take();
    }
}

#[test]
fn a_run_says_its_gpu_error_in_one_row() {
    let mut r = rig("gpu-errors-run", Lang::En);
    let line = "atlas run: error: ATL-RHI-0005: a bad draw (2 times) in `draw`";
    let out = [
        line.to_owned(),
        format!("{line} (10 times)"),
        format!("{line} (100 times)"),
        "atlas run: error: ATL-SIM-0002: failed (3 times)".to_owned(),
    ];
    let shared = r.s.app_mut().shared_mut();
    shared.report_play(out.into_iter().map(PlayOutput::Line).collect());
    let kept = &shared.diagnostics;
    let said: Vec<_> = kept.iter().map(|d| (d.message.as_str(), d.count)).collect();
    let other = "atlas run: error: ATL-SIM-0002: failed (3 times)";
    assert_eq!(said, [(line, 100), (other, 1)]);
}

#[test]
fn only_a_count_at_the_end_of_a_gpu_error_is_read() {
    let code = "ATL-RHI-0005";
    for line in [
        "atlas run: error: ATL-RHI-0005: a (x times)",
        "atlas run: error: ATL-RHI-0005: a",
        "atlas run: error: ATL-RHI-0005: 10 times)",
        "error: ATL-RHI-0005: a (3 times); b (2 times)",
    ] {
        assert_eq!(counted(code, line.to_owned()), (line.to_owned(), None));
    }
}
