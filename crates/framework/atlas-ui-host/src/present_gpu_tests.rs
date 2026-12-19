//! The presenter on a graphics device: the interface picture (premultiplied sRGB values, the
//! painter's colour pipeline) is laid over a layer exactly as the painter blends, in sRGB
//! values, whatever the target's encoding. Skipped with a message without a software adapter.

use atlas_rhi::{Gpu, TextureFormat, TextureUsage};
use atlas_ui::layout::PhysRect;
use atlas_ui::paint::Surface;

use crate::{Layer, Presenter};

const W: u32 = 256;
const H: u32 = 8;

/// The painter's rule (`atlas-ui` colour pipeline): `out = over + under * (255 - alpha) / 255`,
/// each product rounded to the nearest integer.
fn over(s: [u8; 4], d: [u8; 4]) -> [u8; 4] {
    let keep = 255 - u16::from(s[3]);
    std::array::from_fn(|c| {
        let under = (u16::from(d[c]) * keep + 127) / 255;
        (u16::from(s[c]) + under).min(255) as u8
    })
}

/// Every alpha along x; a premultiplied colour of a different share of it per row and channel.
fn picture() -> Surface {
    let mut image = Surface::new(W, H, 1.0);
    for y in 0..H as usize {
        for x in 0..W as usize {
            let a = x as u32;
            let share = [y as u32 * 37 % 256, 255 - y as u32 * 29, y as u32 * 11];
            let at = y * image.stride + x * 4;
            for (c, s) in share.iter().enumerate() {
                image.data[at + c] = (a * s / 255) as u8;
            }
            image.data[at + 3] = a as u8;
        }
    }
    image
}

/// The layer under it: a different value per row and channel, the extremes included.
fn under() -> Vec<u8> {
    let rows = [
        [0, 255, 128, 255],
        [1, 254, 37, 255],
        [200, 13, 90, 255],
        [255, 0, 64, 255],
        [77, 177, 222, 255],
        [128, 128, 128, 255],
        [3, 250, 6, 255],
        [180, 60, 240, 255],
    ];
    (0..H as usize)
        .flat_map(|y| std::iter::repeat_n(rows[y], W as usize).flatten())
        .collect()
}

#[test]
fn the_presenter_blends_the_picture_over_a_layer_as_the_painter_does() {
    let gpu = match Gpu::shared_headless_software() {
        Ok(gpu) => gpu,
        Err(e) => {
            eprintln!("skipping GPU test: {e}"); // api-style: allow(print) a skipped test says so
            return;
        }
    };
    let image = picture();
    let below = under();
    let whole = PhysRect {
        x: 0,
        y: 0,
        w: W.cast_signed(),
        h: H.cast_signed(),
    };
    // An sRGB target (a window, the view's frames) and a plain one: the same bytes.
    for format in [TextureFormat::Rgba8UnormSrgb, TextureFormat::Rgba8Unorm] {
        let layer = gpu
            .create_texture("layer", W, H, format, TextureUsage::SAMPLED)
            .unwrap();
        gpu.write_texture(&layer, &below).unwrap();
        let target = gpu
            .create_texture(
                "target",
                W,
                H,
                format,
                TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
            )
            .unwrap();
        let mut presenter = Presenter::for_format(&gpu, format).unwrap();
        let layers = [Layer {
            texture: &layer,
            rect: whole,
        }];
        let stats = presenter
            .draw_into(&gpu, &target, &image, &[whole], &layers)
            .unwrap();
        assert!(stats.presented);
        let got = gpu.read_texture(&target).unwrap();
        let mut wrong = Vec::new();
        for y in 0..H as usize {
            for x in 0..W as usize {
                let at = y * image.stride + x * 4;
                let s: [u8; 4] = image.data[at..at + 4].try_into().unwrap();
                let i = (y * W as usize + x) * 4;
                let d: [u8; 4] = below[i..i + 4].try_into().unwrap();
                let shown: [u8; 4] = got[i..i + 4].try_into().unwrap();
                if shown != over(s, d) {
                    wrong.push((x, y, s, d, shown, over(s, d)));
                }
            }
        }
        assert!(
            wrong.is_empty(),
            "{format:?}: {} of {} pixels differ from the painter's rule, first (x, y, picture, \
             layer, shown, expected): {:?}",
            wrong.len(),
            W * H,
            &wrong[..wrong.len().min(4)]
        );
    }
}

#[test]
fn the_presenter_refuses_a_target_of_another_size_or_format() {
    let Ok(gpu) = Gpu::shared_headless_software() else {
        return;
    };
    let image = Surface::new(4, 4, 1.0);
    let mut presenter = Presenter::for_format(&gpu, TextureFormat::Rgba8UnormSrgb).unwrap();
    let usage = TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC;
    let small = gpu
        .create_texture("small", 2, 4, TextureFormat::Rgba8UnormSrgb, usage)
        .unwrap();
    let plain = gpu
        .create_texture("plain", 4, 4, TextureFormat::Rgba8Unorm, usage)
        .unwrap();
    for target in [&small, &plain] {
        let error = presenter.draw_into(&gpu, target, &image, &[], &[]);
        assert!(error.is_err(), "{:?}", target.format());
    }
}

#[test]
fn the_presenter_shaders_validate_without_a_gpu() {
    for srgb in [false, true] {
        let source = format!("const SRGB: bool = {srgb};{}", crate::present_gpu::SHADER);
        if let Err(e) = atlas_shader::validate_wgsl("atlas-ui-host/src/present_gpu.rs", &source) {
            panic!("{}", e.to_diagnostic().message);
        }
    }
    if let Err(e) = atlas_shader::validate_wgsl(
        "atlas-ui-host/src/present_gpu.rs",
        crate::present_gpu::LAYER_SHADER,
    ) {
        panic!("{}", e.to_diagnostic().message);
    }
}
