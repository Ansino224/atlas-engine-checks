//! The GPU cost of each anti-aliasing option, shadow filter and view texture: one 1280x720 frame of a lit scene
//! (a floor, 400 cubes, the sun's shadow, a tone curve) drawn and read back, so the time includes
//! the whole frame on the device. The read-back is the same for every option, so the difference
//! between two options is the cost of the option. `ATLAS_TEST_GPU=software` measures the software
//! adapter instead of the graphics card. Run with `cargo bench -p atlas-render --bench aa`.

use atlas_math::{Mat4, Vec3};
use atlas_render::{
    AaMode, Camera, CameraStack, DrawItem, Grade, Light, MeshData, RenderSettings, Renderer,
    SceneLighting, ShadowFilter, SunShadow, ToneMap, ViewRect, ViewSize, ViewTexture,
};
use atlas_rhi::{Gpu, Texture, TextureFormat, TextureUsage};

const WIDTH: u32 = 1280;
const HEIGHT: u32 = 720;
const FORMAT: TextureFormat = TextureFormat::Rgba8UnormSrgb;

/// The anti-aliasing options measured, by name.
const MODES: [&str; 8] = [
    "off",
    "msaa2",
    "msaa4",
    "msaa8",
    "fxaa",
    "fxaa_sharpen",
    "fxaa_scale75",
    "tonemap_pass",
];

/// The shadow filters measured, by settings name.
const FILTERS: [&str; 3] = ["hard", "pcf3x3", "disk16"];

/// The view textures drawn beside the frame, each 256 by 256 and laid in a corner of it.
const VIEWS: [usize; 3] = [0, 1, 2];

fn main() {
    divan::main();
}

fn gpu() -> Option<Gpu> {
    let software = std::env::var("ATLAS_TEST_GPU").is_ok_and(|v| v == "software");
    let gpu = if software {
        Gpu::headless_software()
    } else {
        Gpu::headless()
    };
    match gpu {
        Ok(gpu) => {
            eprintln!("adapter: {:?}", gpu.adapter_info());
            Some(gpu)
        }
        Err(e) => {
            eprintln!("no adapter: {e}");
            None
        }
    }
}

fn settings(mode: &str) -> RenderSettings {
    let with = |aa_mode, msaa_samples| RenderSettings {
        aa_mode,
        msaa_samples,
        ..RenderSettings::default()
    };
    match mode {
        "msaa2" => with(AaMode::Msaa, 2),
        "msaa4" => with(AaMode::Msaa, 4),
        "msaa8" => with(AaMode::Msaa, 8),
        "fxaa" => with(AaMode::Fxaa, 1),
        "fxaa_sharpen" => RenderSettings {
            sharpen: 0.3,
            ..with(AaMode::Fxaa, 1)
        },
        "fxaa_scale75" => RenderSettings {
            scale: 0.75,
            ..with(AaMode::Fxaa, 1)
        },
        _ => with(AaMode::None, 1),
    }
}

/// A renderer for `settings` with the scene uploaded, its items, and a target to draw into.
fn scene(
    gpu: &Gpu,
    settings: &RenderSettings,
    tone_pass: bool,
) -> Option<(Renderer, Vec<DrawItem>, Texture)> {
    let made = if tone_pass {
        let aa = atlas_render::ResolvedAa {
            tone_map_pass: true,
            ..atlas_render::ResolvedAa::OFF
        };
        Renderer::with_aa(gpu, FORMAT, aa)
    } else {
        Renderer::with_settings(gpu, FORMAT, settings)
    };
    let mut renderer = made.ok()?;
    let floor = renderer
        .add_mesh(gpu, &MeshData::cuboid([40.0, 0.1, 40.0]))
        .ok()?;
    let cube = renderer.add_mesh(gpu, &MeshData::cuboid([0.4; 3])).ok()?;
    renderer.set_lighting(Some(SceneLighting {
        zenith: [0.2, 0.4, 0.8],
        horizon: [0.7, 0.75, 0.8],
        ground: [0.6, 0.3, 0.1],
        sun_color: [1.0, 0.9, 0.8],
        sun_intensity: 1.2,
        fog_start: 20.0,
        fog_end: 80.0,
        ..SceneLighting::default()
    }));
    renderer.set_grade(Grade {
        tone_map: ToneMap::Agx,
        exposure_ev: 0.0,
        ..Grade::default()
    });
    renderer.set_sun_shadow(Some(SunShadow::default()));
    let mut items = vec![DrawItem {
        mesh: floor,
        matrix: Mat4::from_translation(Vec3::new(0.0, -0.1, 0.0)),
        color: [0.8, 0.8, 0.8, 1.0],
        texture: None,
        material: None,
    }];
    for i in 0..400 {
        let (x, z) = (f64::from(i % 20), f64::from(i / 20));
        items.push(DrawItem {
            mesh: cube,
            matrix: Mat4::from_translation(Vec3::new(x * 1.5 - 15.0, 0.4, -z * 1.5)),
            color: [0.9, 0.5, 0.2, 1.0],
            texture: None,
            material: None,
        });
    }
    let target = gpu
        .create_texture(
            "bench target",
            WIDTH,
            HEIGHT,
            FORMAT,
            TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC,
        )
        .ok()?;
    Some((renderer, items, target))
}

fn camera() -> Camera {
    Camera::looking_at(
        Vec3::new(0.0, 6.0, 10.0),
        Vec3::new(0.0, 0.0, -8.0),
        Vec3::Y,
    )
}

fn light() -> Light {
    Light {
        direction: Vec3::new(0.4, -1.0, -0.3),
        ambient: 0.3,
    }
}

/// One frame drawn and read back (the read-back waits for the device).
fn frame(gpu: &Gpu, renderer: &mut Renderer, items: &[DrawItem], target: &Texture) {
    if let Err(error) = renderer.render(
        gpu,
        target,
        &camera(),
        &light(),
        items,
        [0.0, 0.0, 0.0, 1.0],
    ) {
        eprintln!("the bench frame fails: {error}");
        return;
    }
    let _ = gpu.read_texture(target);
}

#[divan::bench(args = MODES, sample_count = 20, sample_size = 1)]
fn aa_frame(bencher: divan::Bencher<'_, '_>, mode: &str) {
    let Some(gpu) = gpu() else { return };
    let Some((mut renderer, items, target)) = scene(&gpu, &settings(mode), mode == "tonemap_pass")
    else {
        eprintln!("{mode}: not available on this device");
        return;
    };
    for warning in renderer.take_aa_warnings() {
        eprintln!("{mode}: {warning}");
    }
    frame(&gpu, &mut renderer, &items, &target);
    bencher.bench_local(|| frame(&gpu, &mut renderer, &items, &target));
}

#[divan::bench(args = FILTERS, sample_count = 20, sample_size = 1)]
fn shadow_filter(bencher: divan::Bencher<'_, '_>, filter: &str) {
    let Some(gpu) = gpu() else { return };
    let Some((mut renderer, items, target)) = scene(&gpu, &settings("off"), false) else {
        return;
    };
    renderer.set_shadow_filter(ShadowFilter::from_name(filter).unwrap_or_default());
    frame(&gpu, &mut renderer, &items, &target);
    bencher.bench_local(|| frame(&gpu, &mut renderer, &items, &target));
}

/// A frame at MSAA 4x with `count` view textures of the whole scene seen from above, each laid
/// into the picture: the difference between two counts is the cost of one view.
#[divan::bench(args = VIEWS, sample_count = 20, sample_size = 1)]
fn view_textures(bencher: divan::Bencher<'_, '_>, count: usize) {
    let Some(gpu) = gpu() else { return };
    let Some((mut renderer, items, target)) = scene(&gpu, &settings("msaa4"), false) else {
        return;
    };
    let names: Vec<String> = (0..count).map(|i| format!("view{i}")).collect();
    let above = Camera::looking_at(
        Vec3::new(0.0, 40.0, -14.0),
        Vec3::new(0.0, 0.0, -14.1),
        Vec3::Y,
    );
    let views: Vec<ViewTexture<'_>> = names
        .iter()
        .map(|name| ViewTexture {
            name,
            texture: None,
            size: ViewSize::Fixed(256, 256),
            camera: above,
            stack: CameraStack::default(),
        })
        .collect();
    let corner = |(name, x): (&String, i32)| ViewRect {
        name: name.clone(),
        rect: [x, 8, 256, 256],
        clip: [0, 0, 1280, 720],
    };
    let rects: Vec<ViewRect> = names.iter().zip([8, 272]).map(corner).collect();
    let mut draw = || {
        let black = [0.0, 0.0, 0.0, 1.0];
        let drawn = renderer
            .render_views(&gpu, &target, &views, &light(), &items, black)
            .and_then(|()| {
                renderer.render(&gpu, &target, &camera(), &light(), &items, black)?;
                renderer.lay_views(&gpu, &target, &rects)
            });
        if let Err(error) = drawn {
            eprintln!("the bench frame fails: {error}");
            return;
        }
        let _ = gpu.read_texture(&target);
    };
    draw();
    bencher.bench_local(draw);
}
