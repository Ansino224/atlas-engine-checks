//! The scene's look in the viewport: the default look as a preview while the scene has no
//! `Environment`, the scene's own once it has one (the same settings the runtime draws with),
//! and the command that writes the preview into the scene.

use atlas_platform::Key as PKey;
use atlas_reflect::Reflect;
use atlas_render::ToneMap;
use atlas_runtime::Simulation as _;
use atlas_scene::Environment;
use atlas_scene_render::{scene_shading, shading};

use crate::session::ThemeChoice;
use crate::strings::Lang;
use crate::studio_support::{Rig, CTRL, SHIFT};

const SCENE: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_boxone1\", name: \"Box\", transform: { position: [0.0, 0.5, 0.0] },
      Look: { r: 0.8, g: 0.8, b: 0.8 } },
    { id: \"ent_envone1\", name: \"Environment\",
      Environment: { sky_zenith: [0.1, 0.3, 0.9], tone_curve: \"neutral\", sun_azimuth: 120.0, fog_end: 80.0 } },
  ],
}
";

const BARE: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_boxone1\", name: \"Box\", transform: { position: [0.0, 0.5, 0.0] },
      Look: { r: 0.8, g: 0.8, b: 0.8 } },
  ],
}
";

#[test]
fn studio_and_runtime_apply_the_same_shading() {
    let rig = Rig::with("env-parity", SCENE, (640, 360), Lang::En, ThemeChoice::Dark);
    let view = &rig.studio().shared().view;
    assert_eq!(view.scene_environment(), Some("ent_envone1"));
    let studio = view.shading();
    assert_eq!(studio.grade.tone_map, ToneMap::Neutral);
    assert_eq!(
        studio.lighting.zenith.map(f32::to_bits),
        [0.1_f32, 0.3, 0.9].map(f32::to_bits)
    );
    assert_eq!(studio.lighting.fog_end.to_bits(), 80.0_f32.to_bits());

    // What the runtime reads: the scene document as written, through the same function.
    let text = std::fs::read_to_string(rig.dir.path().join("scenes/main.atl")).unwrap();
    let doc = atlas_format::parse("main.atl", &text, &atlas_format::Limits::default()).unwrap();
    assert_eq!(
        scene_shading(&doc.value).unwrap(),
        Some(studio),
        "one path, one look"
    );
    let mut run = atlas_runtime::run_project(rig.dir.path(), |_| {}).unwrap();
    assert!(
        run.diagnostic_lines().unwrap().is_empty(),
        "the game loads the scene"
    );
    // What the game hands its renderer: the same shading, and the same sun in its extract.
    assert_eq!(
        run.shading(),
        Some(&studio),
        "one look in the editor and the game"
    );
    assert_eq!(run.host().extract().light, studio.light);
}

#[test]
fn project_shadow_cascade_keys_reach_the_studio_viewport() {
    let dir = crate::studio_support::Folder::project("env-cascades", SCENE);
    std::fs::write(
        dir.path().join("settings.atl"),
        "//! atlas settings 1\n{ render: { shadow: { directional: { cascades: 3, distance: 90.0, first_far: 7.0, overlap: 0.3, lambda: 0.4, resolution: 1536 } } } }\n",
    )
    .unwrap();
    let mut s = crate::session::Session::studio(
        crate::tests::bridge(),
        &crate::studio_support::options((640, 360), Lang::En, ThemeChoice::Dark),
    );
    s.app_mut()
        .set_components(crate::studio_support::components());
    s.app_mut().open(dir.path()).unwrap();
    let mut rig = Rig { s, dir };
    rig.settle();
    let expected = atlas_render::SunShadow {
        cascades: 3,
        distance: 90.0,
        first_far: 7.0,
        overlap: 0.3,
        lambda: 0.4,
        resolution: 1536,
        ..atlas_render::SunShadow::default()
    };
    let studio = rig.studio().shared().view.shading();
    assert_eq!(
        studio.shadow,
        Some(expected),
        "the viewport's sun follows the keys"
    );
    // The game draws the same sun.
    let run = atlas_runtime::run_project(rig.dir.path(), |_| {}).unwrap();
    assert_eq!(
        run.shading(),
        Some(&studio),
        "one look in the editor and the game"
    );
}

#[test]
fn project_contact_keys_reach_the_studio_viewport() {
    let dir = crate::studio_support::Folder::project("env-contact", SCENE);
    std::fs::write(
        dir.path().join("settings.atl"),
        "//! atlas settings 1\n{ render: { shadow: { contact: { length: 0.5, steps: 24, thickness: 0.05 } } } }\n",
    )
    .unwrap();
    let mut s = crate::session::Session::studio(
        crate::tests::bridge(),
        &crate::studio_support::options((640, 360), Lang::En, ThemeChoice::Dark),
    );
    s.app_mut()
        .set_components(crate::studio_support::components());
    s.app_mut().open(dir.path()).unwrap();
    let mut rig = Rig { s, dir };
    rig.settle();
    let expected = atlas_render::ContactShadow {
        length: 0.5,
        steps: 24,
        thickness: 0.05,
    };
    let view = &rig.studio().shared().view;
    assert_eq!(
        view.contact_shadow(),
        Some(expected),
        "the view follows the keys"
    );
    // The lit pass hands them to the renderer; unlit draws no shadow at all.
    assert_eq!(
        crate::viewport::render::pass_light(view).contact,
        Some(expected)
    );
    // The game draws the same contact shadows.
    let run = atlas_runtime::run_project(rig.dir.path(), |_| {}).unwrap();
    assert_eq!(
        run.contact_shadow(),
        Some(expected),
        "one look in the editor and the game"
    );

    // The viewport's renderer is set with them when it draws.
    if let Ok(gpu) = atlas_rhi::Gpu::shared_headless() {
        let view = &rig.studio().shared().view;
        let mut renderer = crate::viewport::render::ViewportRenderer::new(&gpu).unwrap();
        renderer.draw(&gpu, view, (64, 64)).unwrap();
        assert_eq!(renderer.renderer_mut().contact_shadow(), Some(expected));
    } else {
        eprintln!("skipping the GPU half: no adapter");
    }

    // Unlit: none.
    rig.s
        .app_mut()
        .shared_mut()
        .view
        .camera_op(|c| c.shading = crate::viewport::camera::ShadingMode::Unlit);
    let view = &rig.studio().shared().view;
    assert_eq!(crate::viewport::render::pass_light(view).contact, None);
}

#[test]
fn project_occlusion_key_reaches_the_studio_viewport() {
    use atlas_render::AoMode;
    let mut rig = Rig::with(
        "env-occlusion",
        SCENE,
        (640, 360),
        Lang::En,
        ThemeChoice::Dark,
    );
    let look = |rig: &Rig| crate::viewport::render::pass_light(&rig.studio().shared().view).ao;
    assert_eq!(look(&rig), AoMode::Off, "off by default");
    let cheap = atlas_project::ProjectRender {
        ao: "cheap",
        ..atlas_project::ProjectRender::default()
    };
    rig.s.app_mut().shared_mut().view.set_project_render(cheap);
    assert_eq!(look(&rig), AoMode::Cheap, "the lit view follows the key");
    if let Ok(gpu) = atlas_rhi::Gpu::shared_headless() {
        let view = &rig.studio().shared().view;
        let mut renderer = crate::viewport::render::ViewportRenderer::new(&gpu).unwrap();
        renderer.draw(&gpu, view, (64, 64)).unwrap();
        assert_eq!(renderer.renderer_mut().ambient_occlusion(), AoMode::Cheap);
    } else {
        eprintln!("skipping the GPU half: no adapter");
    }
    // Unlit shows the plain colour.
    rig.s
        .app_mut()
        .shared_mut()
        .view
        .camera_op(|c| c.shading = crate::viewport::camera::ShadingMode::Unlit);
    assert_eq!(look(&rig), AoMode::Off);
}

#[test]
fn studio_without_contact_keys_draws_contact_shadows() {
    // The design's default for projects: on, with the renderer's defaults.
    let rig = Rig::with(
        "env-contact-default",
        SCENE,
        (640, 360),
        Lang::En,
        ThemeChoice::Dark,
    );
    assert_eq!(
        rig.studio().shared().view.contact_shadow(),
        Some(atlas_render::ContactShadow::default())
    );
}

#[test]
fn studio_command_writes_preview_preset_into_scene() {
    let mut r = Rig::with("env-add", BARE, (1280, 720), Lang::En, ThemeChoice::Dark);
    let view = &r.studio().shared().view;
    assert_eq!(view.scene_environment(), None);
    let preview = shading("preview", &Environment::default()).unwrap();
    assert_eq!(view.shading(), preview, "the preview is the default look");
    let text = std::fs::read_to_string(r.dir.path().join("scenes/main.atl")).unwrap();
    let doc = atlas_format::parse("main.atl", &text, &atlas_format::Limits::default()).unwrap();
    assert_eq!(
        scene_shading(&doc.value).unwrap(),
        None,
        "a game draws the engine default"
    );

    r.key(PKey::Char('P'), &[CTRL, SHIFT]);
    r.type_text("environment");
    assert_eq!(
        r.studio().palette_results().first().map(String::as_str),
        Some(crate::viewport::ENVIRONMENT_ADD)
    );
    r.key(PKey::Enter, &[]);
    r.settle();
    assert_eq!(r.entity_count(), 2, "{:?}", r.studio().shared().diagnostics);
    let p = r.studio().shared().project.as_ref().unwrap();
    let row = p
        .scene()
        .unwrap()
        .entities()
        .iter()
        .find(|e| e.fields.iter().any(|(k, _)| k == "Environment"))
        .cloned()
        .unwrap();
    let value = &row
        .fields
        .iter()
        .find(|(k, _)| k == "Environment")
        .unwrap()
        .1;
    let mut written = Environment::stylised();
    written.apply(value).unwrap();
    assert_eq!(written, Environment::default());
    let view = &r.studio().shared().view;
    assert_eq!(view.scene_environment(), Some(row.id.as_str()));
    assert_eq!(view.shading(), preview, "the picture does not jump");
}

#[test]
fn the_sky_behind_the_view_is_a_choice() {
    use super::camera::ViewportCamera;
    use super::render::pass_light;
    let mut r = crate::studio_support::Rig::with(
        "sa16-sky",
        "//! atlas scene 1
{
  entities: [
    { id: \"ent_empty1\", name: \"Empty\", transform: { position: [0.0, 0.0, 0.0] } },
  ],
}
",
        (1280, 720),
        crate::strings::Lang::En,
        crate::session::ThemeChoice::Dark,
    );
    let drawn = |r: &crate::studio_support::Rig| {
        let light = pass_light(&r.studio().shared().view);
        light.shading.map(|s| s.lighting.sky)
    };
    assert_eq!(drawn(&r), Some(true), "as the game draws it");
    r.s.app_mut().shared_mut().view.camera_op(|c| c.sky = false);
    assert_eq!(drawn(&r), Some(false));
    let camera = *r.studio().shared().view.camera();
    let text = camera.to_text();
    assert_eq!(ViewportCamera::from_text(&text).map(|c| c.sky), Some(false));
    // A view saved before the choice draws it, and one that draws it is saved as before.
    let drawn = ViewportCamera {
        sky: true,
        ..camera
    };
    assert!(!drawn.to_text().contains("sky"));
    assert_eq!(ViewportCamera::from_text(&drawn.to_text()), Some(drawn));
}
