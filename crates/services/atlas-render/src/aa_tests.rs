//! The anti-aliasing settings and their resolver, without a device: the defaults, the names, the
//! render size and every downgrade with its coded warning.

use atlas_config::{Config, Configurable, Layer};
use atlas_rhi::{Capabilities, TextureFormat};

use crate::aa::{render_size, resolve_aa, AaMode, RenderSettings, ResolvedAa, ShadowFilter};
use crate::{AoMode, Pending};

/// The baseline capabilities with exactly `samples` multisample counts on every format.
fn caps_with(samples: &[u32]) -> Capabilities {
    let mut caps = Capabilities::software_baseline();
    for (_, f) in &mut caps.formats {
        f.multisample_2 = samples.contains(&2);
        f.multisample_4 = samples.contains(&4);
        f.multisample_8 = samples.contains(&8);
    }
    caps
}

fn msaa(samples: u32) -> RenderSettings {
    RenderSettings {
        aa_mode: AaMode::Msaa,
        msaa_samples: samples,
        ..RenderSettings::default()
    }
}

const FORMAT: TextureFormat = TextureFormat::Rgba8UnormSrgb;

#[test]
fn msaa_falls_back_with_a_coded_warning() {
    // 8 asked, only 4 offered: 4, and one warning that names the two counts.
    let (aa, warnings) = resolve_aa(&msaa(8), &caps_with(&[4]), FORMAT);
    assert_eq!(aa.samples, 4);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    let text = warnings[0].to_string();
    assert!(text.contains("ATL-RENDER-0016"), "{text}");
    assert!(text.contains('8') && text.contains('4'), "{text}");
    // 2 asked on a device with no multisampling at all: one sample, one warning.
    let (aa, warnings) = resolve_aa(&msaa(2), &caps_with(&[]), FORMAT);
    assert_eq!((aa.samples, warnings.len()), (1, 1));
    // A count the device has: no warning.
    let (aa, warnings) = resolve_aa(&msaa(8), &caps_with(&[2, 4, 8]), FORMAT);
    assert_eq!((aa.samples, warnings.len()), (8, 0));
    let (aa, warnings) = resolve_aa(&msaa(2), &caps_with(&[2, 4]), FORMAT);
    assert_eq!((aa.samples, warnings.len()), (2, 0));
    // A count that is not a power of two goes down to the next one the device has.
    let (aa, warnings) = resolve_aa(&msaa(5), &caps_with(&[2, 4]), FORMAT);
    assert_eq!((aa.samples, warnings.len()), (4, 1));
    // One sample is simply "no multisampling", not a downgrade.
    let (aa, warnings) = resolve_aa(&msaa(1), &caps_with(&[4]), FORMAT);
    assert_eq!((aa.samples, warnings.len()), (1, 0));
}

#[test]
fn a_format_without_the_count_decides_the_fallback() {
    // The scene target (16-bit float) lacks 8 while the output format has it: 4.
    let mut caps = caps_with(&[4, 8]);
    for (format, f) in &mut caps.formats {
        if *format == TextureFormat::Rgba16Float {
            f.multisample_8 = false;
        }
    }
    let (aa, warnings) = resolve_aa(&msaa(8), &caps, FORMAT);
    assert_eq!((aa.samples, warnings.len()), (4, 1));
}

#[test]
fn the_modes_not_written_yet_fall_back_to_fxaa_with_a_warning() {
    for mode in [AaMode::Smaa, AaMode::Taa] {
        let settings = RenderSettings {
            aa_mode: mode,
            ..RenderSettings::default()
        };
        let (aa, warnings) = resolve_aa(&settings, &caps_with(&[4]), FORMAT);
        assert!(aa.fxaa, "{mode:?}");
        assert_eq!(
            aa.samples, 1,
            "{mode:?}: no multisampling with a spatial mode"
        );
        assert_eq!(warnings.len(), 1, "{mode:?}");
        assert!(warnings[0].to_string().contains(mode.name()));
    }
}

#[test]
fn none_and_fxaa_draw_one_sample_and_msaa_no_fxaa() {
    let caps = caps_with(&[4]);
    let none = RenderSettings {
        aa_mode: AaMode::None,
        ..RenderSettings::default()
    };
    let (aa, warnings) = resolve_aa(&none, &caps, FORMAT);
    assert_eq!(aa, ResolvedAa::OFF);
    assert!(warnings.is_empty());
    assert!(!aa.post_chain(), "nothing on: the frame draws as before");
    let fxaa = RenderSettings {
        aa_mode: AaMode::Fxaa,
        ..RenderSettings::default()
    };
    let (aa, _) = resolve_aa(&fxaa, &caps, FORMAT);
    assert!(aa.fxaa && aa.samples == 1 && aa.post_chain());
    let (aa, _) = resolve_aa(&RenderSettings::default(), &caps, FORMAT);
    assert!(!aa.fxaa && aa.samples == 4 && aa.post_chain());
}

#[test]
fn out_of_range_values_are_clamped_with_a_warning() {
    let caps = caps_with(&[4]);
    let settings = RenderSettings {
        aa_mode: AaMode::None,
        sharpen: 3.0,
        scale: 0.1,
        ..RenderSettings::default()
    };
    let (aa, warnings) = resolve_aa(&settings, &caps, FORMAT);
    assert_eq!((aa.sharpen, aa.scale), (1.0, 0.25));
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    let settings = RenderSettings {
        aa_mode: AaMode::None,
        sharpen: f32::NAN,
        scale: f32::INFINITY,
        ..RenderSettings::default()
    };
    let (aa, warnings) = resolve_aa(&settings, &caps, FORMAT);
    assert_eq!((aa.sharpen, aa.scale), (0.0, 1.0));
    assert_eq!(warnings.len(), 2);
    // In range: exact, no warning, and the post chain runs for either.
    let settings = RenderSettings {
        aa_mode: AaMode::None,
        sharpen: 0.25,
        scale: 0.5,
        ..RenderSettings::default()
    };
    let (aa, warnings) = resolve_aa(&settings, &caps, FORMAT);
    assert_eq!((aa.sharpen, aa.scale, warnings.len()), (0.25, 0.5, 0));
    assert!(aa.post_chain());
}

#[test]
fn render_size_follows_the_scale_and_rounds_up_to_even() {
    assert_eq!(render_size((1920, 1080), 1.0), (1920, 1080));
    assert_eq!(
        render_size((1921, 1081), 1.0),
        (1921, 1081),
        "scale 1 keeps odd sizes"
    );
    assert_eq!(render_size((1920, 1080), 0.5), (960, 540));
    assert_eq!(render_size((101, 51), 0.5), (52, 26));
    assert_eq!(render_size((1, 1), 0.25), (1, 1), "never above the display");
    assert_eq!(render_size((3, 3), 0.25), (2, 2));
    assert_eq!(render_size((0, 7), 0.5), (1, 4), "never below one pixel");
    assert_eq!(render_size((100, 100), 2.0), (100, 100), "no supersampling");
}

#[test]
fn default_settings_are_msaa_4x_with_pcf() {
    let d = RenderSettings::default();
    assert_eq!(
        (
            d.aa_mode,
            d.msaa_samples,
            d.sharpen,
            d.scale,
            d.shadow_filter
        ),
        (AaMode::Msaa, 4, 0.0, 1.0, ShadowFilter::Pcf3x3)
    );
}

#[test]
fn names_round_trip_and_unknown_names_are_none() {
    for mode in AaMode::ALL {
        assert_eq!(AaMode::from_name(mode.name()), Some(mode));
    }
    for filter in ShadowFilter::ALL {
        assert_eq!(ShadowFilter::from_name(filter.name()), Some(filter));
    }
    assert_eq!(AaMode::from_name("MSAA"), None);
    assert_eq!(ShadowFilter::from_name(""), None);
}

#[test]
fn the_specs_hold_the_defaults_and_read_back_what_a_project_sets() {
    let mut config = Config::new(RenderSettings::specs()).unwrap();
    assert_eq!(RenderSettings::read(&config), RenderSettings::default());
    for (key, value) in [
        ("render.aa.mode", "fxaa".into()),
        ("render.aa.msaa_samples", 8_i64.into()),
        ("render.aa.sharpen", 0.5.into()),
        ("render.scale", 0.75.into()),
        ("render.shadow.filter", "disk16".into()),
        ("render.post.ao", "cheap".into()),
        ("render.shader.pending", "skip".into()),
    ] {
        config.set(Layer::Project, key, value).unwrap();
    }
    assert_eq!(
        RenderSettings::read(&config),
        RenderSettings {
            aa_mode: AaMode::Fxaa,
            msaa_samples: 8,
            sharpen: 0.5,
            scale: 0.75,
            shadow_filter: ShadowFilter::Disk16,
            ao: AoMode::Cheap,
            pending: Pending::Skip,
        }
    );
    // The specs refuse what the resolver could not use.
    assert!(config
        .set(Layer::Project, "render.aa.mode", "dlss".into())
        .is_err());
    assert!(config
        .set(Layer::Project, "render.scale", 0.1.into())
        .is_err());
}

#[test]
fn the_null_renderer_reports_the_chosen_technique() {
    use crate::{Camera, Light, NullRenderer, RenderBackend};
    let (aa, _) = resolve_aa(
        &RenderSettings {
            aa_mode: AaMode::Fxaa,
            sharpen: 0.3,
            ..RenderSettings::default()
        },
        &caps_with(&[4]),
        FORMAT,
    );
    let mut null = NullRenderer::new(FORMAT).with_aa(aa);
    assert_eq!(null.aa(), aa);
    let camera = Camera::looking_at(
        atlas_math::Vec3::new(0.0, 0.0, 5.0),
        atlas_math::Vec3::ZERO,
        atlas_math::Vec3::Y,
    );
    let light = Light {
        direction: atlas_math::Vec3::NEG_Z,
        ambient: 0.2,
    };
    null.render(&camera, &light, &[], [0.0; 4]).unwrap();
    let graph = null.frame_graph_json();
    for pass in ["tonemap", "aa.fxaa", "aa.sharpen"] {
        assert!(graph.contains(pass), "{pass}: {graph}");
    }
    // Off: the frame of before anti-aliasing.
    let mut off = NullRenderer::new(FORMAT);
    assert_eq!(off.aa(), ResolvedAa::OFF);
    off.render(&camera, &light, &[], [0.0; 4]).unwrap();
    assert!(!off.frame_graph_json().contains("tonemap"));
}

#[test]
fn settings_from_names_keep_known_names_and_default_the_rest() {
    let s = RenderSettings::from_names(("fxaa", 8), (0.5, 0.75), "disk16");
    assert_eq!(
        s,
        RenderSettings {
            aa_mode: AaMode::Fxaa,
            msaa_samples: 8,
            sharpen: 0.5,
            scale: 0.75,
            shadow_filter: ShadowFilter::Disk16,
            ao: AoMode::Off,
            pending: Pending::Ubershader,
        }
    );
    let unknown = RenderSettings::from_names(("dlss", 4), (0.0, 1.0), "soft");
    assert_eq!(unknown, RenderSettings::default());
}
