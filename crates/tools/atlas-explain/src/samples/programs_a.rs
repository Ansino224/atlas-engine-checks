//! Sample programs, group a: domains asset, cfg, cmd, coll, core, ecs. The table is in `samples.rs`.

// Clippy accepts a wildcard of `super` when the crate is built for tests, so the expectation holds only otherwise.
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the programs share the imports and helpers of the table file, and a list of 60 names would hide each program"
    )
)]
use super::*;

pub(super) fn core_0003() -> AtlasError {
    struct Physics;
    impl Module for Physics {
        fn name(&self) -> &'static str {
            "physics"
        }
    }
    let built = AppBuilder::new()
        .add_module(Physics)
        .add_module(Physics)
        .build();
    built.err().unwrap_or_else(unexpected)
}

pub(super) fn core_0004() -> AtlasError {
    struct Renderer;
    impl Module for Renderer {
        fn name(&self) -> &'static str {
            "renderer"
        }
        fn dependencies(&self) -> &'static [&'static str] {
            &["window"]
        }
    }
    let built = AppBuilder::new().add_module(Renderer).build();
    built.err().unwrap_or_else(unexpected)
}

pub(super) fn core_0005() -> AtlasError {
    struct Chicken;
    struct Egg;
    impl Module for Chicken {
        fn name(&self) -> &'static str {
            "chicken"
        }
        fn dependencies(&self) -> &'static [&'static str] {
            &["egg"]
        }
    }
    impl Module for Egg {
        fn name(&self) -> &'static str {
            "egg"
        }
        fn dependencies(&self) -> &'static [&'static str] {
            &["chicken"]
        }
    }
    let built = AppBuilder::new()
        .add_module(Chicken)
        .add_module(Egg)
        .build();
    built.err().unwrap_or_else(unexpected)
}

pub(super) fn core_0010() -> AtlasError {
    let args = ["--ticks=many".to_owned()];
    BootConfig::from_args(args).err().unwrap_or_else(unexpected)
}

pub(super) fn core_0011() -> AtlasError {
    let args = ["--clock=simulated".to_owned()];
    let built =
        BootConfig::from_args(args).and_then(|config| AppBuilder::new().config(config).build());
    match built {
        Ok(mut app) => app.run_frame(0.016).err().unwrap_or_else(unexpected),
        Err(error) => error,
    }
}

pub(super) fn core_0013() -> AtlasError {
    let built = AppBuilder::new().build();
    match built {
        Ok(mut app) => app.run_headless().err().unwrap_or_else(unexpected),
        Err(error) => error,
    }
}

pub(super) fn core_0014() -> AtlasError {
    let text = "name = \"ship\"";
    let edit = Edit {
        span: Span::new("ship.atl", 5, 400),
        replacement: "title".to_owned(),
    };
    apply_edits(text, &[&edit]).err().unwrap_or_else(unexpected)
}

pub(super) fn core_0015() -> AtlasError {
    let text = "name = \"ship\"";
    let first = Edit {
        span: Span::new("ship.atl", 0, 6),
        replacement: "title".to_owned(),
    };
    let second = Edit {
        span: Span::new("ship.atl", 4, 8),
        replacement: "=".to_owned(),
    };
    apply_edits(text, &[&first, &second])
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn core_0016() -> AtlasError {
    struct Audio;
    impl Module for Audio {
        fn name(&self) -> &'static str {
            "audio"
        }
        fn requires(&self) -> &'static [&'static str] {
            &["audio-device"]
        }
    }
    let built = AppBuilder::new().add_module(Audio).build();
    built.err().unwrap_or_else(unexpected)
}

pub(super) fn core_0017() -> AtlasError {
    struct Window;
    struct Headless;
    impl Module for Window {
        fn name(&self) -> &'static str {
            "window"
        }
        fn provides(&self) -> &'static [&'static str] {
            &["display"]
        }
    }
    impl Module for Headless {
        fn name(&self) -> &'static str {
            "headless"
        }
        fn incompatible(&self) -> &'static [&'static str] {
            &["display"]
        }
    }
    let built = AppBuilder::new()
        .add_module(Window)
        .add_module(Headless)
        .build();
    built.err().unwrap_or_else(unexpected)
}

pub(super) fn cfg_0001() -> AtlasError {
    let Ok(mut config) = Config::new(vec![Spec::new("sim.tick_rate", 60.0)]) else {
        return unexpected();
    };
    config
        .set(Layer::Project, "sim.tickrate", 30.0.into())
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn cfg_0002() -> AtlasError {
    let Ok(mut config) = Config::new(vec![Spec::new("sim.tick_rate", 60.0)]) else {
        return unexpected();
    };
    config
        .set(Layer::Project, "sim.tick_rate", "fast".into())
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn cfg_0003() -> AtlasError {
    let spec = Spec::new("sim.tick_rate", 60.0).range(1.0, 1000.0);
    let Ok(mut config) = Config::new(vec![spec]) else {
        return unexpected();
    };
    config
        .set(Layer::Project, "sim.tick_rate", 5000.0.into())
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn cfg_0004() -> AtlasError {
    let spec = Spec::new("gfx.quality", "high").choices(&["low", "medium", "high"]);
    let Ok(mut config) = Config::new(vec![spec]) else {
        return unexpected();
    };
    config
        .set(Layer::User, "gfx.quality", "ultra".into())
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn cfg_0005() -> AtlasError {
    let specs = vec![Spec::new("sim.gravity", 9.8), Spec::new("sim.gravity", 1.6)];
    Config::new(specs).err().unwrap_or_else(unexpected)
}

pub(super) fn cfg_0006() -> AtlasError {
    let Ok(mut config) = Config::new(vec![Spec::new("sim.tick_rate", 60.0)]) else {
        return unexpected();
    };
    let assignments = ["sim.tick_rate=fast".to_owned()];
    config
        .load_assignments(Layer::Command, assignments)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn cfg_0011() -> AtlasError {
    let spec = Spec::new("engine.version", "1.0").read_only();
    let Ok(mut config) = Config::new(vec![spec]) else {
        return unexpected();
    };
    config
        .set(Layer::Project, "engine.version", "2.0".into())
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn cfg_0012() -> AtlasError {
    let spec = Spec::new("sim.gravity", 9.8_f64).scope(Scope::Simulation);
    let Ok(mut config) = Config::new(vec![spec]) else {
        return unexpected();
    };
    config.set_protected(true);
    config
        .set(Layer::User, "sim.gravity", 1.0_f64.into())
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn cfg_0007() -> AtlasError {
    let spec = Spec::new("net.max_packet", 1400_i64)
        .range(64.0, 65_535.0)
        .scope(Scope::Security);
    let Ok(mut config) = Config::new(vec![spec]) else {
        return unexpected();
    };
    config
        .set(Layer::Package, "net.max_packet", 65_000_i64.into())
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn cfg_0008() -> AtlasError {
    let spec = Spec::new("sim.tick_rate", 5000.0).range(1.0, 1000.0);
    Config::new(vec![spec]).err().unwrap_or_else(unexpected)
}

pub(super) fn cfg_0010() -> AtlasError {
    let Ok(mut config) = Config::new(vec![Spec::new("gfx.shadows", 2_i64)]) else {
        return unexpected();
    };
    config
        .set_tagged(
            Layer::Project,
            &["Mobile Phone!"],
            "gfx.shadows",
            0_i64.into(),
        )
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn coll_0001() -> AtlasError {
    let mut world = CollisionWorld::<3>::new(Broadphase::Bvh);
    let first = Collider::new(7, Shape::ball(0.5), [0.0, 0.0, 0.0]);
    let second = Collider::new(7, Shape::ball(0.5), [4.0, 0.0, 0.0]);
    let _ = world.add(first);
    world.add(second).err().unwrap_or_else(unexpected)
}

pub(super) fn coll_0002() -> AtlasError {
    let mut world = CollisionWorld::<3>::new(Broadphase::Bvh);
    let broken = Collider::new(1, Shape::ball(0.5), [f64::NAN, 0.0, 0.0]);
    world.add(broken).err().unwrap_or_else(unexpected)
}

pub(super) fn coll_0003() -> AtlasError {
    ResponseMatrix::parse("solid, probe", "solid:passive=ignore")
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn coll_0004() -> AtlasError {
    ResponseMatrix::parse("solid, probe", "solid:probe=bounce")
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn coll_0005() -> AtlasError {
    let mut world = CollisionWorld::<2>::new(Broadphase::Bvh);
    let stretched = Rotation::from_matrix([[2.0, 0.0], [0.0, 1.0]]);
    let collider = Collider::new(1, Shape::cuboid([1.0, 1.0]), [0.0, 0.0]).rotated(stretched);
    world.add(collider).err().unwrap_or_else(unexpected)
}

pub(super) fn coll_0006() -> AtlasError {
    let square = [
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 0.0, 1.0],
        [0.0, 0.0, 1.0],
    ];
    ConvexHull::new(&square).err().unwrap_or_else(unexpected)
}

pub(super) fn coll_0007() -> AtlasError {
    let points = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]];
    let counted_from_one = [[1, 3, 2]];
    TriangleMesh::new(&points, &counted_from_one)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn coll_0008() -> AtlasError {
    let heights = [0.0, 0.5, 0.25, 0.0];
    Heightfield::new(3, 2, &heights, [1.0, 1.0])
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn coll_0009() -> AtlasError {
    Cylinder::new(0.5, 0.0).err().unwrap_or_else(unexpected)
}

pub(super) fn coll_0010() -> AtlasError {
    let arrow = [[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [1.5, 0.5]];
    Polygon::new(&arrow, 0.0).err().unwrap_or_else(unexpected)
}

pub(super) fn coll_0011() -> AtlasError {
    fit_ball(&[]).err().unwrap_or_else(unexpected)
}

pub(super) fn cmd_0001() -> AtlasError {
    cmd_run(
        command::Grants::all(),
        "demo.missing",
        Value::Struct(vec![]),
        false,
    )
}

pub(super) fn cmd_0002() -> AtlasError {
    let mut registry = command::Registry::<i64>::new();
    let spec = || {
        command::CommandSpec::new(
            "demo.read",
            "A demo command",
            command::Tier::Read,
            command::Schema::Any,
            command::Schema::Any,
            Value::Null,
        )
    };
    let _ = registry.register(spec(), |_, _| Ok(command::Done::new(Value::Null)));
    registry
        .register(spec(), |_, _| Ok(command::Done::new(Value::Null)))
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn cmd_0003() -> AtlasError {
    // The schema asks for a text `name`; the example is a number.
    let args =
        command::Schema::Object(vec![command::Field::required("name", command::Schema::Str)]);
    let spec = command::CommandSpec::new(
        "demo.rename",
        "Rename",
        command::Tier::Edit,
        args,
        command::Schema::Any,
        Value::Int(1),
    );
    let mut registry = command::Registry::<i64>::new();
    registry
        .register(spec, |_, _| Ok(command::Done::new(Value::Null)))
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn cmd_0004() -> AtlasError {
    // `demo.read` takes no fields.
    let args = Value::Struct(vec![("extra".to_owned(), Value::Int(1))]);
    cmd_run(command::Grants::all(), "demo.read", args, false)
}

pub(super) fn cmd_0005() -> AtlasError {
    cmd_run(
        command::Grants::read_only(),
        "demo.edit",
        Value::Struct(vec![]),
        false,
    )
}

pub(super) fn cmd_0006() -> AtlasError {
    cmd_run(
        command::Grants::all(),
        "demo.wipe",
        Value::Struct(vec![]),
        false,
    )
}

pub(super) fn cmd_0007() -> AtlasError {
    cmd_run(
        command::Grants::all(),
        "demo.focus",
        Value::Struct(vec![]),
        false,
    )
}

pub(super) fn cmd_0010() -> AtlasError {
    let mut commands = cmd_dispatcher(false);
    commands.set_default_grants(command::Grants::all());
    let Ok(actor) = command::Actor::agent("agent-1") else {
        return unexpected();
    };
    let steps = [
        command::Step::new("demo.edit", Value::Struct(vec![])),
        command::Step::new("demo.missing", Value::Struct(vec![])),
    ];
    let mode = command::BatchMode::Atomic;
    commands
        .batch(&mut 0, &actor, &steps, mode, false)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn cmd_0011() -> AtlasError {
    let mut commands = cmd_dispatcher(false);
    commands.set_default_grants(command::Grants::all());
    let Ok(actor) = command::Actor::agent("agent-1") else {
        return unexpected();
    };
    let edit = command::Request::new("demo.edit", Value::Struct(vec![]));
    let _ = commands.run(&mut 0, &actor, &edit);
    let _ = commands.run(&mut 0, &actor, &edit);
    // The latest step is `u2`; `u1` is older.
    commands
        .undo(&mut 0, &actor, "u1")
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn cmd_0012() -> AtlasError {
    command::Actor::agent("two words")
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn asset_0001() -> AtlasError {
    let entries = [
        asset_entry("tex_9q2x8", "textures/rock.atl"),
        asset_entry("tex_9q2x8", "copy/rock.atl"),
    ];
    AssetIndex::from_entries(entries.into_iter().flatten())
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn asset_0002() -> AtlasError {
    let Ok(id) = StableId::parse("tex_zzzzz") else {
        return unexpected();
    };
    let Ok(index) = AssetIndex::from_entries(asset_entry("tex_9q2x8", "textures/rock.atl")) else {
        return unexpected();
    };
    index.path_of(&id).err().unwrap_or_else(unexpected)
}

pub(super) fn asset_0003() -> AtlasError {
    ProjectPath::new("../outside.atl")
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn asset_0008() -> AtlasError {
    reference_problem("albedo: { ref: \"tex_zzzzz\" }")
}

pub(super) fn asset_0009() -> AtlasError {
    reference_problem("sky: { ref: \"textures/sky.png\" }")
}

pub(super) fn asset_0006() -> AtlasError {
    let folder = std::env::temp_dir().join("atlas-sample-asset-files");
    let made = std::fs::create_dir_all(&folder)
        .and_then(|()| std::fs::write(folder.join("a.atl"), "x"))
        .and_then(|()| std::fs::write(folder.join("b.atl"), "x"));
    let Ok(project) = made
        .map_err(|_| ())
        .and_then(|()| Project::open(&folder).map_err(|_| ()))
    else {
        return unexpected();
    };
    let limits = ProjectLimits {
        max_files: 1,
        ..ProjectLimits::default()
    };
    project
        .with_limits(limits)
        .list_documents()
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn asset_0007() -> AtlasError {
    let folder = std::env::temp_dir().join("atlas-sample-asset-size");
    let made = std::fs::create_dir_all(&folder)
        .and_then(|()| std::fs::write(folder.join("big.atl"), "0123456789"));
    let (Ok(project), Ok(path)) = (
        made.map_err(|_| ())
            .and_then(|()| Project::open(&folder).map_err(|_| ())),
        ProjectPath::new("big.atl"),
    ) else {
        return unexpected();
    };
    let limits = ProjectLimits {
        max_file_bytes: 4,
        ..ProjectLimits::default()
    };
    project
        .with_limits(limits)
        .read(&path)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn ecs_0001() -> AtlasError {
    struct Position;
    let mut world = World::new();
    world
        .spawn((Position, Position))
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn ecs_0002() -> AtlasError {
    struct Position;
    let mut world = World::new();
    let _ = world.spawn((Position,));
    world
        .for_each::<(&Position, &mut Position)>(|_, _| {})
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn ecs_0003() -> AtlasError {
    struct Tag;
    let mut world = World::new();
    let _ = world.spawn((Tag,));
    let saved = world.allocator_state();
    world
        .restore_allocator(saved)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn ecs_0004() -> AtlasError {
    let mut world = World::new();
    let mut state = world.allocator_state();
    state.free = vec![99];
    world
        .restore_allocator(state)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn ecs_0005() -> AtlasError {
    struct Position;
    let mut world = World::new();
    let both = [
        Access::new().writes::<Position>(),
        Access::new().reads::<Position>(),
    ];
    world.split(&both).err().unwrap_or_else(unexpected)
}

pub(super) fn ecs_0006() -> AtlasError {
    struct Position;
    struct Velocity;
    let mut world = World::new();
    let _ = world.spawn((Position, Velocity));
    let access = Access::new().reads::<Position>();
    let Ok(mut parts) = world.split([&access]) else {
        return unexpected();
    };
    parts[0]
        .for_each::<(&Velocity,)>(|_, _| {})
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn ecs_0007() -> AtlasError {
    #[derive(Clone, Copy)]
    struct Tag;
    let mut world = World::new();
    let _ = world.spawn((Tag,));
    // One more than fit; a value without size takes no memory.
    let every: Box<[(Tag,)]> = Box::new([(Tag,); u32::MAX as usize]);
    world
        .spawn_bulk(every.into_vec())
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn ecs_0008() -> AtlasError {
    let mut world = World::new();
    if let Ok(entity) = world.spawn((1_u8,)) {
        world.set_lod(&atlas_ecs::LevelWriter::claim(), entity, SimLod::Dormant);
    }
    world
        .set_lod_period(SimLod::Dormant, 32)
        .err()
        .unwrap_or_else(unexpected)
}
