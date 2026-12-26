//! Sample programs, group f: domains PHYS (physics), RENDER (materials, anti-aliasing, the sun's cascades) and PROJECT (render settings). The table is in `samples.rs`.

// Clippy accepts a wildcard of `super` when the crate is built for tests, so the expectation holds only otherwise.
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the programs share the imports and helpers of the table file"
    )
)]
use super::*;
use atlas_physics::rapier::RapierBackend;
use atlas_physics::{
    BodyDesc, BodyKind, JointId, Motor, PhysicsBackend, PhysicsSettings, PhysicsState,
    Shape as BodyShape,
};

/// Shared setup of the physics samples: an empty world with the default settings.
fn physics_world() -> Option<RapierBackend> {
    RapierBackend::new(PhysicsSettings::default()).ok()
}

pub(super) fn phys_0001() -> AtlasError {
    let Some(mut world) = physics_world() else {
        return unexpected();
    };
    let ball = BodyDesc::new(
        BodyKind::Dynamic,
        BodyShape::Sphere { radius: 0.5 },
        atlas_math::Vec3::ZERO,
    );
    let Ok(body) = world.add_body(&ball) else {
        return unexpected();
    };
    let _ = world.remove_body(body);
    world.body(body).err().unwrap_or_else(unexpected)
}

pub(super) fn phys_0002() -> AtlasError {
    let Some(mut world) = physics_world() else {
        return unexpected();
    };
    let ball = BodyDesc::new(
        BodyKind::Dynamic,
        BodyShape::Sphere { radius: -1.0 },
        atlas_math::Vec3::ZERO,
    );
    world.add_body(&ball).err().unwrap_or_else(unexpected)
}

pub(super) fn phys_0004() -> AtlasError {
    let Some(mut world) = physics_world() else {
        return unexpected();
    };
    let foreign = PhysicsState::new("another-backend", 0, Box::new(()));
    world
        .restore_state(&foreign)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn phys_0005() -> AtlasError {
    let Some(mut world) = physics_world() else {
        return unexpected();
    };
    let motor = Motor {
        target_position: 1.0,
        target_velocity: 0.0,
        stiffness: 100.0,
        damping: 20.0,
        max_force: 1000.0,
    };
    world
        .set_joint_motor(JointId::from_raw(42), motor)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn phys_0019() -> AtlasError {
    let Some(world) = physics_world() else {
        return unexpected();
    };
    let Ok(mut bytes) = world.save_state().and_then(|s| world.encode_state(&s)) else {
        return unexpected();
    };
    // A byte of the payload changed after the save.
    if let Some(last) = bytes.last_mut() {
        *last ^= 1;
    }
    world.decode_state(&bytes).err().unwrap_or_else(unexpected)
}

pub(super) fn phys_0015() -> AtlasError {
    let text = "//! atlas physics_material 1\n{ friction: 0.4, restitution: 1.5 }\n";
    atlas_assets::physics_material_of("materials/rubber.atl", text)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn render_0014() -> AtlasError {
    let mut renderer = NullRenderer::new(TextureFormat::Rgba8Unorm);
    let shiny = atlas_render::Material {
        roughness: 1.5,
        ..atlas_render::Material::default()
    };
    renderer
        .add_material(&shiny)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn render_0015() -> AtlasError {
    let mut renderer = NullRenderer::new(TextureFormat::Rgba8Unorm);
    if renderer.add_mesh(&MeshData::cuboid([0.5; 3])).is_err() {
        return unexpected();
    }
    let camera = Camera::looking_at(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, Vec3::Y);
    let light = Light {
        direction: Vec3::NEG_Z,
        ambient: 0.2,
    };
    let item = DrawItem {
        mesh: 0,
        matrix: Mat4::IDENTITY,
        color: [1.0; 4],
        texture: None,
        material: Some(0),
    };
    renderer
        .render(&camera, &light, &[item], [0.0, 0.0, 0.0, 1.0])
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn render_0016() -> AtlasError {
    // Eight samples per pixel asked of a device that offers four (the WebGPU baseline).
    let settings = atlas_render::RenderSettings {
        aa_mode: atlas_render::AaMode::Msaa,
        msaa_samples: 8,
        ..atlas_render::RenderSettings::default()
    };
    let device = atlas_rhi::Capabilities::software_baseline();
    let format = atlas_rhi::TextureFormat::Rgba8UnormSrgb;
    let (_used, warnings) = atlas_render::resolve_aa(&settings, &device, format);
    warnings.into_iter().next().unwrap_or_else(unexpected)
}

pub(super) fn render_0017() -> AtlasError {
    // Four cascades over 50 metres whose first one would end at 80: nothing is left for the
    // other three, so the first far bound comes down to a quarter of the distance.
    let shadow = atlas_render::SunShadow {
        cascades: 4,
        distance: 50.0,
        first_far: 80.0,
        ..atlas_render::SunShadow::default()
    };
    let (_used, warnings) = shadow.resolved();
    warnings.into_iter().next().unwrap_or_else(unexpected)
}

pub(super) fn render_0020() -> AtlasError {
    // What `Renderer::take_warnings` holds after a driver refused the shadow pass, which no
    // program can make a driver do.
    let reason = atlas_core::err!(
        atlas_rhi::errors::PIPELINE_FAILED,
        label = "atlas-render shadow",
        reason = "the driver ran out of memory"
    );
    atlas_core::err!(
        atlas_render::errors::PASS_OFF,
        pass = "the sun's shadows",
        reason = reason
    )
}

pub(super) fn render_0018() -> AtlasError {
    // What `Renderer::render_views` answers when a host that checks no loop (a project run
    // refuses them at load with ATL-SCENE-0023) gives it a camera that sees its own texture.
    atlas_core::err!(atlas_render::errors::VIEW_READS_ITSELF, view = "map")
}

pub(super) fn render_0019() -> AtlasError {
    // A host frees a picture while a material still samples it.
    let mut renderer = NullRenderer::new(TextureFormat::Rgba8Unorm);
    let Ok(texture) = renderer.add_texture(1, 1, &[255; 4], true) else {
        return unexpected();
    };
    let material = atlas_render::Material {
        normal_texture: Some(texture),
        ..atlas_render::Material::default()
    };
    if renderer.add_material(&material).is_err() {
        return unexpected();
    }
    renderer
        .remove_texture(texture)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn project_0028() -> AtlasError {
    // A settings document that asks for three samples per pixel.
    atlas_project::render_settings_of(
        "settings.atl",
        "//! atlas settings 1
{ render: { aa: { msaa_samples: 3 } } }
",
    )
    .err()
    .unwrap_or_else(unexpected)
}
