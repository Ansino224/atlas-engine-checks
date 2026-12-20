//! The GPU picture of the screenshot stage: the imported model of the Gate A scene drawn by the
//! viewport renderer on the adapter, alone and framed, in the solid pass only (the grid, the
//! outline and the gizmo rasterise differently on each driver), compared with its reference at
//! the tolerance the renderer's own references use across drivers. With no adapter the stage
//! says so and passes on the CPU picture alone.

use std::path::Path;

use atlas_core::Result;
use atlas_image::{Image, Tolerance};

use super::stage_error;
use crate::session::Session;
use crate::shell::Studio;
use crate::viewport::bridge::Shape;
use crate::viewport::render::ViewportRenderer;
use crate::viewport::state::ViewState;

/// The size of the GPU picture.
const SIZE: (u32, u32) = (320, 200); // fixed: small enough to store, large enough to see the texture
/// The reference of the GPU picture.
const REFERENCE: &[u8] = include_bytes!("../../tests/golden/gate_a_model_gpu.png");
/// Where `--update` writes it.
const REFERENCE_PATH: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/golden/gate_a_model_gpu.png"
);

/// The view of the open scene's model entities alone, framed from the side and above.
fn model_view(shown: &ViewState) -> Option<ViewState> {
    let mut view = ViewState::default();
    view.meshes = shown.meshes.clone();
    let mut entities: Vec<&str> = shown
        .draw
        .items()
        .filter(|i| matches!(i.shape, Shape::Model { .. }))
        .map(|i| i.entity.as_str())
        .collect();
    entities.dedup();
    for entity in entities {
        view.draw.set_entity(entity, shown.draw.of(entity).to_vec());
    }
    let bounds = view.bounds()?;
    view.camera_op(|c| {
        c.yaw = 0.5;
        c.pitch = 0.35;
        c.frame(&bounds, f64::from(SIZE.0) / f64::from(SIZE.1));
    });
    Some(view)
}

/// The detail of the GPU part of the screenshot stage.
///
/// # Errors
/// `ATL-STUDIO-0005` when the picture is outside the tolerance (the actual picture is written
/// next to `dir`), or when the scene has no model; the graphics layer's error.
pub(super) fn model_picture(dir: &Path, session: &Session<Studio>, update: bool) -> Result<String> {
    let Ok(gpu) = atlas_rhi::Gpu::headless() else {
        return Ok("GPU picture skipped: no adapter".to_owned());
    };
    let view = model_view(&session.app().shared().view)
        .ok_or_else(|| stage_error("screenshot", "the scene has no model to draw on the GPU"))?;
    let mut renderer = ViewportRenderer::new(&gpu)?.solid_only();
    renderer.draw(&gpu, &view, SIZE)?;
    let rgba = renderer.read(&gpu)?;
    let mut problems = renderer.take_problems();
    let errors = gpu.errors().take();
    problems.extend(errors.iter().map(|e| (String::new(), e.error())));
    if !problems.is_empty() {
        return Err(stage_error(
            "screenshot",
            format!("the device refused the model: {problems:?}"),
        ));
    }
    let png = atlas_image::encode_png(SIZE.0, SIZE.1, &rgba)?;
    if update {
        atlas_core::fs::write_atomically(Path::new(REFERENCE_PATH), &png).map_err(|e| {
            stage_error("screenshot", format!("cannot write the GPU reference: {e}"))
        })?;
        return Ok("GPU reference rewritten".to_owned());
    }
    let actual = Image::new(SIZE.0, SIZE.1, rgba)?;
    let metrics = atlas_image::compare(&Image::from_png(REFERENCE)?, &actual)?;
    let tolerance = Tolerance::ACROSS_DRIVERS;
    if metrics.psnr < tolerance.min_psnr || metrics.ssim < tolerance.min_ssim {
        let path = dir.with_file_name("gate_a_model_gpu.actual.png");
        let _ = std::fs::write(&path, &png);
        return Err(stage_error(
            "screenshot",
            format!(
                "the GPU picture of the model differs from tests/golden/gate_a_model_gpu.png (PSNR {:.1} dB, SSIM {:.4}); actual: {}",
                metrics.psnr,
                metrics.ssim,
                path.display()
            ),
        ));
    }
    Ok(format!(
        "the GPU picture of the model matches its reference (PSNR {:.1} dB, SSIM {:.4})",
        metrics.psnr, metrics.ssim
    ))
}
