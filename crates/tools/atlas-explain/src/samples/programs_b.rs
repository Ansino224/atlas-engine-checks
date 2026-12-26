//! Sample programs, group b: domains handle, hist, image, import, input, l10n, mcp, project, render. The table is in `samples.rs`.

// Clippy accepts a wildcard of `super` when the crate is built for tests, so the expectation holds only otherwise.
#[cfg_attr(
    not(test),
    expect(
        clippy::wildcard_imports,
        reason = "the programs share the imports and helpers of the table file, and a list of 60 names would hide each program"
    )
)]
use super::*;

pub(super) fn handle_0001() -> AtlasError {
    let mut table = HandleTable::<&str>::new("ships");
    let ship = table.create("falcon");
    let _ = table.remove(ship);
    table.remove(ship).err().unwrap_or_else(unexpected)
}

pub(super) fn handle_0002() -> AtlasError {
    let mut table = HandleTable::<&str>::new("ships");
    let reserved = table.reserve();
    let _ = table.insert(reserved, "falcon");
    table
        .insert(reserved, "heron")
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn handle_0003() -> AtlasError {
    let mut table = HandleTable::<&str>::new("ships");
    let _kept = table.create("falcon");
    table.finish().err().unwrap_or_else(unexpected)
}

pub(super) fn input_0001() -> AtlasError {
    let built = InputBuilder::new()
        .context("menu", ActionMap::new(), true)
        .context("menu", ActionMap::new(), false)
        .build();
    built.err().unwrap_or_else(unexpected)
}

pub(super) fn input_0002() -> AtlasError {
    let built = InputBuilder::new()
        .context("gameplay", ActionMap::new(), false)
        .build();
    match built {
        Ok(mut input) => input.activate("menu").err().unwrap_or_else(unexpected),
        Err(error) => error,
    }
}

pub(super) fn mcp_0001() -> AtlasError {
    parse("{\"name\": }").err().unwrap_or_else(unexpected)
}

pub(super) fn mcp_0002() -> AtlasError {
    let limits = JsonLimits {
        max_depth: 2,
        ..JsonLimits::default()
    };
    parse_with("[[[1]]]", &limits)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn mcp_0003() -> AtlasError {
    write(&Json::Float(f64::NAN))
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn mcp_0004() -> AtlasError {
    match DocsRoot::open(std::path::Path::new(".")) {
        Ok(docs) => docs
            .resolve("../Cargo.toml")
            .err()
            .unwrap_or_else(unexpected),
        Err(error) => error,
    }
}

pub(super) fn mcp_0005() -> AtlasError {
    match DocsRoot::open(std::path::Path::new(".")) {
        Ok(docs) => docs
            .resolve("modules/none.md")
            .err()
            .unwrap_or_else(unexpected),
        Err(error) => error,
    }
}

pub(super) fn mcp_0007() -> AtlasError {
    let docs = match DocsRoot::open(std::path::Path::new(".")) {
        Ok(docs) => docs,
        Err(error) => return error,
    };
    match parse("{\"limit\": 0}") {
        Ok(arguments) => DocsTools::new(docs)
            .call("docs.list", &arguments)
            .and_then(Result::err)
            .unwrap_or_else(unexpected),
        Err(error) => error,
    }
}

pub(super) fn image_0001() -> AtlasError {
    Image::new(2, 2, vec![0; 3])
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn image_0002() -> AtlasError {
    Image::from_png(b"this is not a picture")
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn image_0006() -> AtlasError {
    atlas_image::inflate::inflate(&[0x03], 1024)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn import_0001() -> AtlasError {
    TextureImporter
        .import(b"GIF89a not a png", &ImportSettings::default())
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn import_0002() -> AtlasError {
    let Ok(png) = atlas_image::encode_png(2, 2, &[0; 16]) else {
        return unexpected();
    };
    TextureImporter
        .import(&png[..png.len() - 5], &ImportSettings::default())
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn import_0003() -> AtlasError {
    let Ok(png) = atlas_image::encode_png(4, 1, &[0; 16]) else {
        return unexpected();
    };
    let settings = ImportSettings {
        max_side: 2,
        ..ImportSettings::default()
    };
    TextureImporter
        .import(&png, &settings)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn import_0004() -> AtlasError {
    ImporterSet::standard()
        .import("photo.tga", b"", &ImportSettings::default())
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn import_0005() -> AtlasError {
    ImportSettings::parse(
        "rock.png.atl",
        "//! atlas import 1
{ speed: 3 }
",
    )
    .err()
    .unwrap_or_else(unexpected)
}

fn model(text: &str) -> atlas_core::Result<atlas_import::Imported> {
    GltfImporter::default().import(text.as_bytes(), &ImportSettings::default())
}

pub(super) fn import_0007() -> AtlasError {
    model("{ \"asset\": ").err().unwrap_or_else(unexpected)
}

pub(super) fn import_0008() -> AtlasError {
    let limits = GltfLimits {
        node_count: 1,
        ..GltfLimits::default()
    };
    GltfImporter::with_limits(limits)
        .import(
            br#"{"asset":{"version":"2.0"},"nodes":[{},{}]}"#,
            &ImportSettings::default(),
        )
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn import_0009() -> AtlasError {
    model(
        r#"{"asset":{"version":"2.0"},"buffers":[{"byteLength":8}],"bufferViews":[{"buffer":0,"byteLength":16}]}"#,
    )
    .err()
    .unwrap_or_else(unexpected)
}

pub(super) fn import_0010() -> AtlasError {
    let json = r#"{"asset":{"version":"2.0"},"meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],"accessors":[{"bufferView":0,"componentType":5126,"count":1,"type":"VEC3"}],"bufferViews":[{"buffer":0,"byteLength":12}],"buffers":[{"byteLength":12}]}"#;
    let mut bin = f32::NAN.to_le_bytes().to_vec();
    bin.extend_from_slice(&[0; 8]);
    let mut json = json.as_bytes().to_vec();
    while !json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    let total = u32::try_from(12 + 8 + json.len() + 8 + bin.len()).unwrap_or(0);
    let length = |bytes: &[u8]| u32::try_from(bytes.len()).unwrap_or(0).to_le_bytes();
    let mut file = b"glTF".to_vec();
    file.extend_from_slice(&2_u32.to_le_bytes());
    file.extend_from_slice(&total.to_le_bytes());
    file.extend_from_slice(&length(&json));
    file.extend_from_slice(b"JSON");
    file.extend_from_slice(&json);
    file.extend_from_slice(&length(&bin));
    file.extend_from_slice(b"BIN\0");
    file.extend_from_slice(&bin);
    GltfImporter::default()
        .import(&file, &ImportSettings::default())
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn import_0011() -> AtlasError {
    model(r#"{"asset":{"version":"2.0"},"extensionsRequired":["KHR_materials_clearcoat"]}"#)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn import_0012() -> AtlasError {
    model(r#"{"asset":{"version":"2.0"},"extensionsRequired":["KHR_draco_mesh_compression"]}"#)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn import_0013() -> AtlasError {
    model(
        r#"{"asset":{"version":"2.0"},"buffers":[{"byteLength":4,"uri":"https://example.org/mesh.bin"}]}"#,
    )
    .err()
    .unwrap_or_else(unexpected)
}

pub(super) fn import_0015() -> AtlasError {
    match model(r#"{"asset":{"version":"2.0"},"animations":[{}]}"#) {
        Ok(atlas_import::Imported::Model(model)) => model
            .notes
            .into_iter()
            .next()
            .map_or_else(unexpected, AtlasError::coded),
        _ => unexpected(),
    }
}

pub(super) fn image_0003() -> AtlasError {
    let (Ok(small), Ok(large)) = (Image::new(1, 1, vec![0; 4]), Image::new(2, 2, vec![0; 16]))
    else {
        return unexpected();
    };
    compare(&small, &large).err().unwrap_or_else(unexpected)
}

pub(super) fn image_0004() -> AtlasError {
    let Ok(picture) = Image::new(1, 1, vec![0; 4]) else {
        return unexpected();
    };
    ReferenceSet::new("no-such-references")
        .check("sunset", &picture, Tolerance::EXACT)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn hist_0001() -> AtlasError {
    let Ok(store) = Store::open(std::env::temp_dir().join("atlas-sample-store")) else {
        return unexpected();
    };
    store
        .get(&Hash::of(b"never stored"))
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn hist_0003() -> AtlasError {
    let mut tree = Tree::default();
    tree.insert("../outside.atl".to_owned(), Hash::of(b"data"))
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn hist_0004() -> AtlasError {
    let Ok(store) = Store::open(std::env::temp_dir().join("atlas-sample-limit")) else {
        return unexpected();
    };
    store
        .with_max_object_size(8)
        .put(&[0_u8; 100])
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn project_0001() -> AtlasError {
    let text = "//! atlas project 1
{ name: \"arena\", engine_api: \"0.1..0.2\", trust: \"full\", entry_scene: \"scenes/main.atl\", settings: \"settings.atl\", gravity: 9.8 }
";
    Manifest::parse("project.atl", text)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn project_0002() -> AtlasError {
    EngineApi::parse("0.2..0.1")
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn project_0004() -> AtlasError {
    Session::open(Path::new("atlas-sample-no-project"))
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn project_0006() -> AtlasError {
    let (mut commands, mut host) = project_host();
    let Ok(actor) = command::Actor::person("ana") else {
        return unexpected();
    };
    commands.set_default_grants(command::Grants::all());
    let request = command::Request::new("project.save", Value::Struct(vec![]));
    commands
        .run(&mut host, &actor, &request)
        .err()
        .unwrap_or_else(unexpected)
}

/// A project in a fresh temporary folder with its entry scene open, and a way to call commands.
pub(super) struct SceneRig {
    pub(super) commands: command::Dispatcher<ProjectHost>,
    pub(super) host: ProjectHost,
    folder: std::path::PathBuf,
}

impl SceneRig {
    pub(super) fn new(tag: &str, open_scene: bool) -> Option<Self> {
        let folder = std::env::temp_dir().join(format!("atlas-sample-scene-{tag}"));
        let _ = std::fs::remove_dir_all(&folder);
        create_project(&folder).ok()?;
        let (mut commands, mut host) = project_host();
        commands.set_default_grants(command::Grants::all());
        host.session = Some(Session::open(&folder).ok()?);
        let mut rig = Self {
            commands,
            host,
            folder,
        };
        if open_scene {
            rig.call("ana", "scene.open", &[]).ok()?;
        }
        Some(rig)
    }

    /// A number written as digits is passed as an integer, anything else as text; `who` is an
    /// agent id, or `person:<id>` for the person.
    pub(super) fn call(
        &mut self,
        who: &str,
        id: &str,
        args: &[(&str, &str)],
    ) -> atlas_core::Result<command::RunResult> {
        let actor = match who.strip_prefix("person:") {
            Some(person) => command::Actor::person(person)?,
            None => command::Actor::agent(who)?,
        };
        let fields = args
            .iter()
            .map(|(k, v)| {
                let value = v
                    .parse::<i64>()
                    .map_or_else(|_| Value::Str((*v).to_owned()), Value::Int);
                ((*k).to_owned(), value)
            })
            .collect();
        let request = command::Request::new(id, Value::Struct(fields));
        self.commands.run(&mut self.host, &actor, &request)
    }

    fn undo(&mut self, who: &str, undo: &str) -> atlas_core::Result<()> {
        let actor = command::Actor::agent(who)?;
        self.commands.undo(&mut self.host, &actor, undo)
    }
}

impl Drop for SceneRig {
    fn drop(&mut self) {
        self.host.session = None;
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

pub(super) fn project_0009() -> AtlasError {
    let Some(mut rig) = SceneRig::new("0009", true) else {
        return unexpected();
    };
    let main = rig.folder.join("scenes/main.atl");
    let _ = std::fs::write(
        &main,
        "//! atlas scene 1
{ entities: [ { id: \"ent_other\" } ] }
",
    );
    rig.call("ana", "scene.find", &[])
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn project_0010() -> AtlasError {
    let Some(mut rig) = SceneRig::new("0010", false) else {
        return unexpected();
    };
    rig.call("ana", "scene.find", &[])
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn project_0011() -> AtlasError {
    let Some(mut rig) = SceneRig::new("0011", false) else {
        return unexpected();
    };
    rig.call("ana", "scene.open", &[("path", "../outside.atl")])
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn project_0012() -> AtlasError {
    let Some(mut rig) = SceneRig::new("0012", true) else {
        return unexpected();
    };
    rig.call("ana", "scene.get", &[("id", "ent_nothing")])
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn project_0013() -> AtlasError {
    let Some(mut rig) = SceneRig::new("0013", true) else {
        return unexpected();
    };
    let made = rig
        .call(
            "ana",
            "scene.entity.create",
            &[("name", "Root"), ("id", "ent_rootx")],
        )
        .and_then(|_| {
            rig.call(
                "ana",
                "scene.entity.create",
                &[
                    ("name", "Leaf"),
                    ("id", "ent_leafx"),
                    ("parent", "ent_rootx"),
                ],
            )
        });
    if made.is_err() {
        return unexpected();
    }
    rig.call(
        "ana",
        "scene.entity.reparent",
        &[("id", "ent_rootx"), ("parent", "ent_leafx")],
    )
    .err()
    .unwrap_or_else(unexpected)
}

pub(super) fn project_0014() -> AtlasError {
    let Some(mut rig) = SceneRig::new("0014", true) else {
        return unexpected();
    };
    rig.call("ana", "scene.entity.create", &[("name", "")])
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn project_0015() -> AtlasError {
    let Some(mut rig) = SceneRig::new("0015", true) else {
        return unexpected();
    };
    let first = rig
        .call(
            "ana",
            "scene.entity.create",
            &[("name", "Door"), ("id", "ent_doorx")],
        )
        .and_then(|_| {
            rig.call(
                "ana",
                "scene.entity.rename",
                &[("id", "ent_doorx"), ("name", "Gate")],
            )
        });
    let (Ok(first), Ok(_)) = (
        first,
        rig.call(
            "bob",
            "scene.entity.rename",
            &[("id", "ent_doorx"), ("name", "Hatch")],
        ),
    ) else {
        return unexpected();
    };
    let Some(undo) = first.undo else {
        return unexpected();
    };
    rig.undo("ana", &undo).err().unwrap_or_else(unexpected)
}

pub(super) fn project_0016() -> AtlasError {
    let Some(mut rig) = SceneRig::new("0016", true) else {
        return unexpected();
    };
    if rig
        .call("ana", "scene.entity.create", &[("name", "Door")])
        .is_err()
    {
        return unexpected();
    }
    rig.call("ana", "scene.close", &[])
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn render_0001() -> AtlasError {
    let mesh = MeshData {
        positions: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        normals: vec![[0.0, 0.0, 1.0]; 3],
        indices: vec![0, 1, 7],
        uvs: Vec::new(),
        double_sided: false,
        alpha: atlas_render::AlphaMode::Opaque,
        tangents: Vec::new(),
        skin: None,
    };
    mesh.validate().err().unwrap_or_else(unexpected)
}

pub(super) fn render_0004() -> AtlasError {
    let format = TextureFormat::Rgba8Unorm;
    let mut graph = FrameGraph::new();
    let target = graph.import("target", TexDesc::new(format, Size::Target, 1));
    let ghost = graph.transient("ghost", TexDesc::new(format, Size::Target, 1));
    let _ = graph.pass("post").sample(ghost).color(target).add();
    graph.mark_output(target);
    let device = DeviceCaps::new(Capabilities::ALL, Tier::T4);
    graph.compile(device).err().unwrap_or_else(unexpected)
}

pub(super) fn render_0005() -> AtlasError {
    let format = TextureFormat::Rgba8Unorm;
    let mut graph = FrameGraph::new();
    let target = graph.import("target", TexDesc::new(format, Size::Target, 1));
    let x = graph.transient("x", TexDesc::new(format, Size::Target, 1));
    let y = graph.transient("y", TexDesc::new(format, Size::Target, 1));
    let _ = graph.pass("a").sample(x).color(y).add();
    let _ = graph.pass("b").sample(y).color(x).add();
    let _ = graph.pass("end").sample(x).sample(y).color(target).add();
    graph.mark_output(target);
    let device = DeviceCaps::new(Capabilities::ALL, Tier::T4);
    graph.compile(device).err().unwrap_or_else(unexpected)
}

pub(super) fn render_0006() -> AtlasError {
    let format = TextureFormat::Rgba8Unorm;
    let mut graph = FrameGraph::new();
    let target = graph.import("target", TexDesc::new(format, Size::Target, 1));
    let _ = graph
        .pass("particles")
        .requires(Capabilities::COMPUTE)
        .color(target)
        .add();
    graph.mark_output(target);
    let device = DeviceCaps::new(Capabilities::NONE, Tier::T4);
    graph.compile(device).err().unwrap_or_else(unexpected)
}

pub(super) fn render_0007() -> AtlasError {
    let format = TextureFormat::Rgba8Unorm;
    let mut graph = FrameGraph::new();
    let target = graph.import("target", TexDesc::new(format, Size::Target, 1));
    let a = graph.transient("a", TexDesc::new(format, Size::Target, 1));
    let b = graph.transient("b", TexDesc::new(format, Size::Target, 1));
    let _ = graph.pass("make a").color(a).add();
    let _ = graph
        .pass("fancy")
        .requires(Capabilities::COMPUTE)
        .sample(a)
        .color(target)
        .add();
    let _ = graph
        .pass("plain")
        .fallback_of("fancy")
        .sample(a)
        .sample(b)
        .color(target)
        .add();
    graph.mark_output(target);
    let device = DeviceCaps::new(Capabilities::NONE, Tier::T4);
    graph.compile(device).err().unwrap_or_else(unexpected)
}

pub(super) fn render_0008() -> AtlasError {
    let format = TextureFormat::Rgba8Unorm;
    let mut graph = FrameGraph::new();
    let target = graph.import("target", TexDesc::new(format, Size::Target, 1));
    let _ = graph.pass("main").color(target).add();
    graph
        .pass("main")
        .color(target)
        .add()
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn render_0009() -> AtlasError {
    let format = TextureFormat::Rgba8Unorm;
    let mut graph = FrameGraph::new();
    let target = graph.import("target", TexDesc::new(format, Size::Target, 1));
    graph.transient("odd", TexDesc::new(format, Size::Target, 3));
    graph.transient("empty", TexDesc::new(format, Size::Fixed(0, 4), 1));
    let _ = graph.pass("main").color(target).add();
    graph.mark_output(target);
    let device = DeviceCaps::new(Capabilities::ALL, Tier::T4);
    graph.compile(device).err().unwrap_or_else(unexpected)
}

pub(super) fn render_0003() -> AtlasError {
    let mut renderer = NullRenderer::new(TextureFormat::Rgba8Unorm);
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
        material: None,
    };
    renderer
        .render(&camera, &light, &[item], [0.0, 0.0, 0.0, 1.0])
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn render_0011() -> AtlasError {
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
        texture: Some(0),
        material: None,
    };
    renderer
        .render(&camera, &light, &[item], [0.0, 0.0, 0.0, 1.0])
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn render_0012() -> AtlasError {
    let mut renderer = NullRenderer::new(TextureFormat::Rgba8Unorm);
    renderer
        .add_texture(0, 0, &[], false)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn hist_0007() -> AtlasError {
    let Ok(repo) = Repo::open(std::env::temp_dir().join("atlas-sample-repo")) else {
        return unexpected();
    };
    let Ok(version) = repo.snapshot("first", "an empty project", 0) else {
        return unexpected();
    };
    repo.restore_paths(&version, &["ship.atl"], 1)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn hist_0002() -> AtlasError {
    let folder = std::env::temp_dir().join("atlas-sample-corrupt");
    let Ok(store) = Store::open(&folder) else {
        return unexpected();
    };
    let Ok(hash) = store.put(b"precious data") else {
        return unexpected();
    };
    let hex = hash.to_string();
    let object = folder.join("objects").join(&hex[..2]).join(&hex[2..]);
    if std::fs::write(object, b"tampered data!").is_err() {
        return unexpected();
    }
    store.get(&hash).err().unwrap_or_else(unexpected)
}

pub(super) fn hist_0005() -> AtlasError {
    Tree::decode(b"this line has no hash")
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn mcp_0006() -> AtlasError {
    // `Cargo.toml` exists next to the crate and at the workspace root, and is a file.
    DocsRoot::open(std::path::Path::new("Cargo.toml"))
        .err()
        .unwrap_or_else(unexpected)
}

// functions end

/// What a sample returns when the program did not fail as it should (the tests then fail on the
/// code it carries).
pub(super) fn l10n_0001() -> AtlasError {
    Locale::parse("english").err().unwrap_or_else(unexpected)
}

pub(super) fn l10n_0002() -> AtlasError {
    Locale::parse("fr").err().unwrap_or_else(unexpected)
}

pub(super) fn l10n_0003() -> AtlasError {
    let Ok(locale) = Locale::parse("es") else {
        return unexpected();
    };
    Translator::new()
        .translate(&locale, "menu.start", &[])
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn l10n_0004() -> AtlasError {
    StringTable::parse(
        "ship.l10n.atl",
        "//! atlas catalogue 1
{ locale: \"es\" }
",
    )
    .err()
    .unwrap_or_else(unexpected)
}

pub(super) fn l10n_0005() -> AtlasError {
    let text = "//! atlas catalogue 1
{ locale: \"es\", messages: [ { key: \"menu.start\", text: \"Empezar\" }, { key: \"menu.start\", text: \"Iniciar\" } ] }
";
    StringTable::parse("ship.l10n.atl", text)
        .err()
        .unwrap_or_else(unexpected)
}

pub(super) fn l10n_0006() -> AtlasError {
    Message::text("Hola {name").err().unwrap_or_else(unexpected)
}

pub(super) fn l10n_0007() -> AtlasError {
    let Ok(locale) = Locale::parse("en") else {
        return unexpected();
    };
    let text = "//! atlas catalogue 1
{ locale: \"en\", messages: [ { key: \"greeting\", text: \"Hello, {name}!\" } ] }
";
    let Ok(table) = StringTable::parse("en.l10n.atl", text) else {
        return unexpected();
    };
    let mut translator = Translator::new();
    translator.insert(table);
    translator
        .translate(&locale, "greeting", &[])
        .err()
        .unwrap_or_else(unexpected)
}
