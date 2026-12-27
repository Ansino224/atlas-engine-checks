//! Sample programs, group c: domains replay, scene, sim, spatial, text, ui, uis, wire. The table is in `samples.rs`.

// Clippy accepts a wildcard of `super` when the crate is built for tests, so the expectation holds only otherwise.
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the programs share the imports and helpers of the table file, and a list of 60 names would hide each program"
    )
)]
use super::*;

pub(super) fn spatial_0001() -> AtlasError {
    SpatialHash::<3, u32>::new(0.0)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn spatial_0002() -> AtlasError {
    let domain = BoxN::new([0.0; 3], [100_000.0; 3]);
    UniformGrid::<3, u32>::build(domain, 1.0, &[])
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn wire_0001() -> AtlasError {
    // Tag 4 is an unsigned number; its value is missing.
    wire_decode(&[4]).err().unwrap_or_else(unexpected)
}

pub(super) fn wire_0002() -> AtlasError {
    wire_decode(&[250]).err().unwrap_or_else(unexpected)
}

pub(super) fn wire_0003() -> AtlasError {
    // Zero in two bytes instead of one: two spellings of one value are refused.
    wire_decode(&[4, 0x80, 0x00])
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn wire_0004() -> AtlasError {
    // The number 1, then a byte that belongs to nothing.
    wire_decode(&[4, 1, 99]).err().unwrap_or_else(unexpected)
}

pub(super) fn wire_0007() -> AtlasError {
    quantize(0.5, 0.0, 1.0, 64).err().unwrap_or_else(unexpected)
}

pub(super) fn sim_0006() -> AtlasError {
    let bands = vec![(100.0, SimLod::Active), (50.0, SimLod::Dormant)];
    FidelityPolicy::new(bands, SimLod::Frozen, 5.0)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn sim_0007() -> AtlasError {
    let Ok(mut sim) = Simulation::new(SimConfig::default()) else {
        return unexpected();
    };
    sim.add(System::new("movement", |_| Ok(())).after("input"));
    sim.step().err().unwrap_or_else(unexpected)
}

pub(super) fn sim_0008() -> AtlasError {
    let Ok(mut sim) = Simulation::new(SimConfig::default()) else {
        return unexpected();
    };
    sim.add(System::new("a", |_| Ok(())).before("b"));
    sim.add(System::new("b", |_| Ok(())).before("a"));
    sim.step().err().unwrap_or_else(unexpected)
}

pub(super) fn scene_0001() -> AtlasError {
    let mut world = World::new();
    let a = world.spawn((LocalTransform(Transform::default()),));
    let b = world.spawn((LocalTransform(Transform::default()),));
    let (Ok(a), Ok(b)) = (a, b) else {
        return unexpected();
    };
    world.insert(a, Parent(b));
    world.insert(b, Parent(a));
    propagate(&mut world).err().unwrap_or_else(unexpected)
}

pub(super) fn scene_0002() -> AtlasError {
    let text = "//! atlas prefab 1\n{ entitys: [] }\n";
    let Ok(document) = format_parse("door.prefab.atl", text, &FormatLimits::default()) else {
        return unexpected();
    };
    Prefab::from_value("door.prefab.atl", &document.value)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn scene_0003() -> AtlasError {
    let text = "//! atlas prefab 1\n{ instances: [ { id: \"ins_door1\", prefab: \"door\" } ] }\n";
    let Ok(document) = format_parse("level.prefab.atl", text, &FormatLimits::default()) else {
        return unexpected();
    };
    let Ok(level) = Prefab::from_value("level.prefab.atl", &document.value) else {
        return unexpected();
    };
    flatten(&level, &PrefabLibrary::new(), &FlattenLimits::default())
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn scene_0004() -> AtlasError {
    let read = |name: &str, other: &str| {
        let text = format!(
            "//! atlas prefab 1
{{ instances: [ {{ id: \"ins_{other}1\", prefab: \"{other}\" }} ] }}
"
        );
        let document = format_parse(name, &text, &FormatLimits::default()).ok()?;
        Prefab::from_value(name, &document.value).ok()
    };
    let (Some(door), Some(gate)) = (
        read("door.prefab.atl", "gate"),
        read("gate.prefab.atl", "door"),
    ) else {
        return unexpected();
    };
    let mut library = PrefabLibrary::new();
    library.insert("door", door.clone());
    library.insert("gate", gate);
    flatten(&door, &library, &FlattenLimits::default())
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn scene_0005() -> AtlasError {
    let door = "//! atlas prefab 1
{ entities: [ { id: \"ent_frame\", hp: 10 } ] }
";
    let level = "//! atlas prefab 1
{ instances: [ { id: \"ins_door1\", prefab: \"door\" } ] }
";
    let read = |name: &str, text: &str| {
        let document = format_parse(name, text, &FormatLimits::default()).ok()?;
        Prefab::from_value(name, &document.value).ok()
    };
    let (Some(door), Some(level)) = (
        read("door.prefab.atl", door),
        read("level.prefab.atl", level),
    ) else {
        return unexpected();
    };
    let mut library = PrefabLibrary::new();
    library.insert("door", door);
    let limits = FlattenLimits {
        max_depth: 0,
        ..FlattenLimits::default()
    };
    flatten(&level, &library, &limits)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn scene_0006() -> AtlasError {
    let door = "//! atlas prefab 1\n{ entities: [ { id: \"ent_frame\", hp: 10 } ] }\n";
    let level = "//! atlas prefab 1\n{ instances: [ { id: \"ins_door1\", prefab: \"door\", overrides: [\n  { target: \"ent_leaf1\", op: \"set\", path: \"hp\", value: 3 } ] } ] }\n";
    let read = |name: &str, text: &str| {
        let document = format_parse(name, text, &FormatLimits::default()).ok()?;
        Prefab::from_value(name, &document.value).ok()
    };
    let (Some(door), Some(level)) = (
        read("door.prefab.atl", door),
        read("level.prefab.atl", level),
    ) else {
        return unexpected();
    };
    let mut library = PrefabLibrary::new();
    library.insert("door", door);
    flatten(&level, &library, &FlattenLimits::default())
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn scene_0007() -> AtlasError {
    let door = "//! atlas prefab 1\n{\n  entities: [ { id: \"ent_frame\", hp: 10 } ],\n  marks: [ { entity: \"ent_frame\", path: \"hp\", mark: \"locked\" } ],\n}\n";
    let level = "//! atlas prefab 1\n{ instances: [ { id: \"ins_door1\", prefab: \"door\", overrides: [\n  { target: \"ent_frame\", op: \"set\", path: \"hp\", value: 3 } ] } ] }\n";
    let read = |name: &str, text: &str| {
        let document = format_parse(name, text, &FormatLimits::default()).ok()?;
        Prefab::from_value(name, &document.value).ok()
    };
    let (Some(door), Some(level)) = (
        read("door.prefab.atl", door),
        read("level.prefab.atl", level),
    ) else {
        return unexpected();
    };
    let mut library = PrefabLibrary::new();
    library.insert("door", door);
    flatten(&level, &library, &FlattenLimits::default())
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn scene_0010() -> AtlasError {
    let text = "//! atlas prefab 1\n{\n  entities: [ { id: \"ent_frame\", hp: 10 } ],\n  marks: [ { entity: \"ent_leaf1\", mark: \"locked\" } ],\n}\n";
    let Ok(document) = format_parse("door.prefab.atl", text, &FormatLimits::default()) else {
        return unexpected();
    };
    let Ok(door) = Prefab::from_value("door.prefab.atl", &document.value) else {
        return unexpected();
    };
    flatten(&door, &PrefabLibrary::new(), &FlattenLimits::default())
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn scene_0008() -> AtlasError {
    let text = "//! atlas prefab 1\n{\n  entities: [ { id: \"ent_frame\", hp: 10 } ],\n  relations: [ { kind: \"hinged_to\", from: \"ent_leaf1\", to: \"ent_frame\" } ],\n}\n";
    let Ok(document) = format_parse("door.prefab.atl", text, &FormatLimits::default()) else {
        return unexpected();
    };
    let Ok(door) = Prefab::from_value("door.prefab.atl", &document.value) else {
        return unexpected();
    };
    flatten(&door, &PrefabLibrary::new(), &FlattenLimits::default())
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn scene_0009() -> AtlasError {
    let door = "//! atlas prefab 1\n{ entities: [ { id: \"ent_frame\", hp: 10 } ] }\n";
    let Ok(seed) = StableId::derive("ent", b"ins_door1/ent_frame") else {
        return unexpected();
    };
    let level = format!(
        "//! atlas prefab 1\n{{ entities: [ {{ id: \"{}\" }} ], instances: [ {{ id: \"ins_door1\", prefab: \"door\" }} ] }}\n",
        seed.as_str()
    );
    let read = |name: &str, text: &str| {
        let document = format_parse(name, text, &FormatLimits::default()).ok()?;
        Prefab::from_value(name, &document.value).ok()
    };
    let (Some(door), Some(level)) = (
        read("door.prefab.atl", door),
        read("level.prefab.atl", &level),
    ) else {
        return unexpected();
    };
    let mut library = PrefabLibrary::new();
    library.insert("door", door);
    flatten(&level, &library, &FlattenLimits::default())
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn scene_0011() -> AtlasError {
    let door = "//! atlas prefab 1\n{ entities: [ { id: \"ent_frame\", hp: 10 } ] }\n";
    let level = "//! atlas prefab 1\n{ instances: [ { id: \"ins_door1\", prefab: \"door\", overrides: [\n  { target: \"ent_frame\", op: \"set\", path: \"id\", value: \"ent_other\" } ] } ] }\n";
    let read = |name: &str, text: &str| {
        let document = format_parse(name, text, &FormatLimits::default()).ok()?;
        Prefab::from_value(name, &document.value).ok()
    };
    let (Some(door), Some(level)) = (
        read("door.prefab.atl", door),
        read("level.prefab.atl", level),
    ) else {
        return unexpected();
    };
    let mut library = PrefabLibrary::new();
    library.insert("door", door);
    flatten(&level, &library, &FlattenLimits::default())
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn scene_0012() -> AtlasError {
    scene_spawn("Barrel: { weight: 3.0 }", "")
}

pub(super) fn scene_0013() -> AtlasError {
    scene_spawn("Crate: 3.0", "")
}

pub(super) fn scene_0014() -> AtlasError {
    scene_spawn("Crate: { weight: \"heavy\" }", "")
}

pub(super) fn scene_0015() -> AtlasError {
    scene_spawn("Crate: { }", "")
}

pub(super) fn scene_0016() -> AtlasError {
    #[derive(Default)]
    struct Crate {
        weight: f64,
    }
    reflect!(Crate { weight: f64 });
    let mut registry = Registry::new();
    if registry.register::<Crate>().is_err() {
        return unexpected();
    }
    registry
        .register::<Crate>()
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn scene_0017() -> AtlasError {
    scene_spawn(
        "Crate: { weight: 1.0 }",
        "{ kind: \"parent\", from: \"ent_crate1\", to: \"ent_crate2\" }, { kind: \"parent\", from: \"ent_crate1\", to: \"ent_crate1\" }",
    )
}

/// A system that writes NaN into a local transform: propagation refuses it and warns.
pub(super) fn scene_0018() -> AtlasError {
    let Ok(mut sim) = Simulation::new(SimConfig::default()) else {
        return unexpected();
    };
    let Ok(lamp) = sim.world.spawn((LocalTransform(Transform::default()),)) else {
        return unexpected();
    };
    sim.add(System::new("sway", move |ctx| {
        if let Some(local) = ctx.world.get_mut::<LocalTransform>(lamp) {
            local.0.translation.x = f64::NAN;
        }
        Ok(())
    }));
    if atlas_scene::add_propagation(&mut sim).is_err() || sim.step().is_err() {
        return unexpected();
    }
    sim.diagnostics
        .recent()
        .into_iter()
        .find(|d| d.code.to_string() == "ATL-SCENE-0018")
        .map_or_else(unexpected, AtlasError::coded)
}

pub(super) fn uis_0001() -> AtlasError {
    let text = "//! atlas scene 1\n{ name: \"Amber\", base: \"dark\" }\n";
    theme_from_text("amber.theme.atl", text)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn uis_0002() -> AtlasError {
    let text = "//! atlas theme 2\n{ name: \"Amber\", base: \"dark\" }\n";
    theme_from_text("amber.theme.atl", text)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn uis_0003() -> AtlasError {
    let text = "//! atlas theme 1\n[\"Amber\", \"dark\"]\n";
    theme_from_text("amber.theme.atl", text)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn uis_0004() -> AtlasError {
    let text = "//! atlas theme 1\n{ name: \"Amber\", base: \"dark\", author: \"me\" }\n";
    theme_from_text("amber.theme.atl", text)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn uis_0005() -> AtlasError {
    let text = "//! atlas theme 1\n{ name: \"Amber\" }\n";
    theme_from_text("amber.theme.atl", text)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn uis_0006() -> AtlasError {
    let text = "//! atlas theme 1\n{ name: \"Amber\", base: 1 }\n";
    theme_from_text("amber.theme.atl", text)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn uis_0007() -> AtlasError {
    let text = "//! atlas theme 1\n{ name: \"Amber\", base: \"sepia\" }\n";
    theme_from_text("amber.theme.atl", text)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn uis_0008() -> AtlasError {
    let named = NamedTheme {
        name: "Amber\tdark".to_owned(),
        theme: Theme::dark(),
    };
    theme_to_text(&named).err().unwrap_or_else(unexpected)
}

pub(super) fn uis_0009() -> AtlasError {
    let text =
        "//! atlas theme 1\n{ name: \"Amber\", base: \"dark\", colors: { acent: \"#e8a33d\" } }\n";
    theme_from_text("amber.theme.atl", text)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn uis_0010() -> AtlasError {
    let text =
        "//! atlas theme 1\n{ name: \"Amber\", base: \"dark\", colors: { accent: \"orange\" } }\n";
    theme_from_text("amber.theme.atl", text)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn sim_0010() -> AtlasError {
    let Ok(mut sim) = Simulation::new(SimConfig::default()) else {
        return unexpected();
    };
    sim.set_strict_schedule(true);
    sim.add(System::new("gravity", |_| Ok(())).writes::<u32>());
    sim.add(System::new("wind", |_| Ok(())).writes::<u32>());
    sim.step().err().unwrap_or_else(unexpected)
}

pub(super) fn replay_0001() -> AtlasError {
    let mut recorder = Recorder::new(1, 64);
    let _ = recorder.checkpoint(10, 0x1111);
    let replayer = Replayer::new(recorder.finish());
    replayer.verify(10, 0x2222).err().unwrap_or_else(unexpected)
}

pub(super) fn replay_0002() -> AtlasError {
    let mut recorder = Recorder::new(1, 64);
    let _ = recorder.input(5, Value::UInt(1));
    recorder
        .input(3, Value::UInt(2))
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn replay_0003() -> AtlasError {
    let mut recorder = Recorder::new(1, 64);
    let _ = recorder.checkpoint(10, 0x1111);
    recorder
        .checkpoint(10, 0x2222)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn replay_0004() -> AtlasError {
    let text = "//! atlas config 1\n{ speed: 1 }\n";
    Recording::from_atl(text).err().unwrap_or_else(unexpected)
}

pub(super) fn replay_0005() -> AtlasError {
    let recording = Recorder::new(1, 64).with_config_hash(0xAAAA).finish();
    Replayer::new(recording)
        .check_config(0xBBBB)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn replay_0006() -> AtlasError {
    let recording = Recorder::new(1, 64).with_header(10, 20).finish();
    Replayer::new(recording)
        .check_header(10, 99)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn replay_0007() -> AtlasError {
    let recording = Recorder::new(1, 64).with_header(10, 20).finish();
    Replayer::new(recording)
        .check_header(99, 20)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn replay_0008() -> AtlasError {
    let recording = Recorder::new(1, 64).finish();
    Replayer::new(recording)
        .check_hash_version(4)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn replay_0009() -> AtlasError {
    atlas_replay::check_distinct_type_ids(&[("Health", 7), ("Mana", 9), ("Armor", 7)])
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn wire_0005() -> AtlasError {
    let limits = WireLimits {
        max_bytes: 2,
        ..WireLimits::default()
    };
    wire_decode_with(&[4, 1, 0, 0], &limits)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn wire_0006() -> AtlasError {
    // Tag 6 is a string of 2 bytes; the bytes are not text.
    wire_decode(&[6, 2, 0xff, 0xfe])
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn wire_0008() -> AtlasError {
    #[derive(Default)]
    struct Position {
        x: f64,
    }
    reflect!(Position { x: f64 });
    let mut world = World::new();
    let _ = world.spawn((Position { x: 1.0 },));
    let mut registry = TypeRegistry::new();
    let _ = registry.register_component::<Position>();
    let mut snapshot = Snapshot::capture(&world, &registry);
    // The entity claims a generation the world never gave it.
    snapshot.entities[0].generation += 1;
    snapshot.restore(&registry).err().unwrap_or_else(unexpected)
}

pub(super) fn wire_0009() -> AtlasError {
    #[derive(Default)]
    struct Position {
        x: f64,
    }
    reflect!(Position { x: f64 });
    #[derive(Default)]
    struct Fuel {
        litres: f64,
    }
    reflect!(Fuel { litres: f64 });
    let mut world = World::new();
    let _ = world.spawn((Position { x: 1.0 },));
    let mut sender = TypeRegistry::new();
    let _ = sender.register_component::<Position>();
    let snapshot = Snapshot::capture(&world, &sender);
    let mut receiver = TypeRegistry::new();
    let _ = receiver.register_component::<Position>();
    let _ = receiver.register_component::<Fuel>();
    snapshot.restore(&receiver).err().unwrap_or_else(unexpected)
}

pub(super) fn wire_0010() -> AtlasError {
    #[derive(Default)]
    struct Position {
        x: f64,
    }
    reflect!(Position { x: f64 });
    let mut world = World::new();
    let ship = world.spawn((Position { x: 1.0 },));
    let mut registry = TypeRegistry::new();
    let _ = registry.register_component::<Position>();
    let first = Snapshot::capture(&world, &registry);
    world.advance_tick();
    let second = Snapshot::capture(&world, &registry);
    world.advance_tick();
    let third = Snapshot::capture(&world, &registry);
    let _ = ship;
    // The delta goes from the second snapshot to the third; the first is the wrong base.
    let Ok(delta) = Delta::between(&second, &third) else {
        return unexpected();
    };
    delta.apply(&first).err().unwrap_or_else(unexpected)
}

#[expect(clippy::panic, reason = "the sample makes a system panic on purpose")]
pub(super) fn sim_0002() -> AtlasError {
    let Ok(mut sim) = Simulation::new(SimConfig::default()) else {
        return unexpected();
    };
    sim.add(
        System::new("explosive", |_| -> Result<()> { panic!("boom") })
            .policy(atlas_sim::FailurePolicy::FailFast),
    );
    sim.step().err().unwrap_or_else(unexpected)
}

pub(super) fn sim_0011() -> AtlasError {
    let Ok(mut sim) = Simulation::new(SimConfig::default()) else {
        return unexpected();
    };
    sim.add(System::new("render", |_| Ok(())).in_group("graphics"));
    sim.step().err().unwrap_or_else(unexpected)
}

pub(super) fn sim_0012() -> AtlasError {
    let Ok(mut sim) = Simulation::new(SimConfig::default()) else {
        return unexpected();
    };
    if sim
        .add_group(atlas_sim::SystemGroup::new("physics"))
        .is_err()
    {
        return unexpected();
    }
    sim.add_group(atlas_sim::SystemGroup::new("physics"))
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn sim_0013() -> AtlasError {
    let Ok(mut sim) = Simulation::new(SimConfig::default()) else {
        return unexpected();
    };
    let first = atlas_sim::SystemGroup::new("physics").before("render");
    let second = atlas_sim::SystemGroup::new("render").before("physics");
    if sim.add_group(first).is_err() || sim.add_group(second).is_err() {
        return unexpected();
    }
    sim.add(System::new("step", |_| Ok(())).in_group("physics"));
    sim.add(System::new("draw", |_| Ok(())).in_group("render"));
    sim.step().err().unwrap_or_else(unexpected)
}

pub(super) fn sim_0014() -> AtlasError {
    let Ok(mut sim) = Simulation::new(SimConfig::default()) else {
        return unexpected();
    };
    for _ in 0..3 {
        if sim.step().is_err() {
            return unexpected();
        }
    }
    let event = atlas_sim::Event {
        kind: 1,
        entity: None,
        data: 0,
    };
    sim.schedule_event(1, event)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn ui_0001() -> AtlasError {
    NodeKind::parse("slider_pro")
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn ui_0003() -> AtlasError {
    let screen = Decl::named("root", NodeKind::Panel)
        .child(Decl::named("row", NodeKind::Label))
        .child(Decl::named("row", NodeKind::Label));
    UiTree::new()
        .reconcile(&screen)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn ui_0011() -> AtlasError {
    atlas_ui::containers::DockTree::from_text(
        "atlas-dock 9
",
    )
    .err()
    .unwrap_or_else(unexpected)
}

pub(super) fn ui_0012() -> AtlasError {
    atlas_ui::containers::DockTree::from_text(
        "atlas-dock 1
docked
  stack 0
",
    )
    .err()
    .unwrap_or_else(unexpected)
}

pub(super) fn ui_0006() -> AtlasError {
    let mut tree = atlas_ui::UiTree::new();
    let mut router = atlas_ui::InputRouter::new();
    let nowhere = atlas_ui::WidgetKey::root(
        atlas_ui::LocalKey::named("nowhere"),
        atlas_ui::NodeKind::Button,
    );
    router
        .focus(&mut tree, nowhere, &mut Vec::new())
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn ui_0004() -> AtlasError {
    let mut style = LayoutStyle::column();
    style.min_width = Len::Px(100.0);
    style.max_width = Len::Px(50.0);
    style.validate().err().unwrap_or_else(unexpected)
}

pub(super) fn text_0001() -> AtlasError {
    atlas_text::FontSystem::new()
        .add_font_bytes(b"not a font".to_vec(), "MIT")
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn text_0002() -> AtlasError {
    atlas_text::FontSystem::new()
        .add_font_bytes(vec![0; atlas_text::system::MAX_FONT_BYTES + 1], "MIT")
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn text_0003() -> AtlasError {
    atlas_text::FontManifest::from_text(
        "atlas-fonts 1
font 00000000000000aa 400 100 normal  Display Face
",
    )
    .and_then(|manifest| manifest.check_licences())
    .err()
    .unwrap_or_else(unexpected)
}

pub(super) fn text_0009() -> AtlasError {
    atlas_text::FontManifest::from_text(
        "atlas-fonts 1
font 00000000000000aa heavy 100 normal MIT Display Face
",
    )
    .err()
    .unwrap_or_else(unexpected)
}

pub(super) fn text_0010() -> AtlasError {
    atlas_text::TextStyle::new(&["Any"], 0.0)
        .validate()
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn ui_0007() -> AtlasError {
    atlas_ui::commands::CommandTable::new()
        .require("scene.nothing")
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn ui_0013() -> AtlasError {
    atlas_ui::commands::When::parse("panel.focused ==")
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn ui_0014() -> AtlasError {
    atlas_ui::commands::Sequence::parse("Ctrl+Hyper+P")
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn ui_0015() -> AtlasError {
    atlas_ui::commands::BindingTable::from_text(
        "atlas-bindings 1
user bind F5 scene.play
",
    )
    .err()
    .unwrap_or_else(unexpected)
}
