//! The stages of the Gate A chain, each a function of the shared state that returns the detail of
//! its line or the coded error that stops the chain.

use std::path::Path;
use std::time::Duration;

use atlas_assets::{Project as AssetProject, ProjectPath};
use atlas_command::Actor;
use atlas_core::Result;
use atlas_history::Sha256;
use atlas_import::{Imported, ImporterSet};
use atlas_mcp::{CmdTools, Json};

use super::{stage_error, Ctx, Done, Stages, FRAMES, GOLDEN, GOLDEN_PATH};
use crate::project::{obj, text};
use crate::session::{Session, SessionOptions, ThemeChoice};
use crate::shell::Studio;
use crate::strings::Lang;
use crate::viewport::bridge::Shape;

/// The texture fixture.
const ROCK: &[u8] = include_bytes!("../../tests/gate-a/rock.png");
/// The model fixture.
const TRI: &[u8] = include_bytes!("../../tests/gate-a/tri.gltf");
/// The size of the Studio picture.
pub(crate) const PICTURE: (u32, u32) = crate::cli::DEFAULT_SIZE; // fixed: the size of the Studio goldens
/// The agent of the edit and live stages.
const AGENT: &str = "gate"; // fixed: the agent id of the chain

/// The stages of the Gate A chain and the Studio they share.
#[derive(Default)]
pub(super) struct StagesA {
    studio: Option<Session<Studio>>,
}

impl Stages for StagesA {
    fn run(
        &mut self,
        stage: &'static str,
        ctx: &mut Ctx,
        _: &mut dyn FnMut() -> Duration,
    ) -> Result<Done> {
        if stage == "native" {
            return super::native::native(ctx);
        }
        run_stage(stage, ctx, &mut self.studio).map(Done::Passed)
    }

    fn end(&mut self, _: &Ctx) {
        self.studio = None;
    }
}

fn run_stage(stage: &str, ctx: &mut Ctx, studio: &mut Option<Session<Studio>>) -> Result<String> {
    match stage {
        "new" => new(ctx),
        "import" => import(ctx),
        "edit" => edit(ctx),
        "check" => cli(ctx, "check"),
        "build" => cli(ctx, "build"),
        "run" => run(ctx),
        "live" => live(ctx, studio),
        "save" => save(ctx, studio),
        "reopen" => reopen(ctx, studio),
        "screenshot" => screenshot(ctx, studio),
        other => Err(stage_error(other, "no such stage")),
    }
}

/// The id of the gate's project: a new one would change the content hash at every run.
const GATE_ID: &str = "gate-0000000000000001"; // fixed: part of the expected hash

fn new(ctx: &Ctx) -> Result<String> {
    let parent = ctx.dir.parent().unwrap_or(&ctx.dir);
    std::fs::create_dir_all(parent)
        .map_err(|e| stage_error("new", format!("cannot create the folder: {}", e.kind())))?;
    let line = ["new", "gate", "--id", GATE_ID].map(str::to_owned);
    let out = atlas_cli::execute(&line, parent);
    if out.code != 0 {
        return Err(stage_error("new", out.stderr.join(" ")));
    }
    Ok(out.stdout.join(" "))
}

fn import(ctx: &Ctx) -> Result<String> {
    let assets = ctx.dir.join("assets");
    let write = |name: &str, bytes: &[u8]| {
        std::fs::create_dir_all(&assets)
            .and_then(|()| std::fs::write(assets.join(name), bytes))
            .map_err(|e| stage_error("import", format!("cannot copy {name}: {}", e.kind())))
    };
    write("rock.png", ROCK)?;
    write("tri.gltf", TRI)?;
    let project = AssetProject::open(&ctx.dir)?;
    let set = ImporterSet::standard();
    let mut detail = Vec::new();
    for path in ["assets/rock.png", "assets/tri.gltf"] {
        let registered = atlas_import::register(&project, &set, &ProjectPath::new(path)?)?;
        detail.push(match registered.imported {
            Imported::Texture(t) => format!("texture {}x{}", t.width, t.height),
            Imported::Model(m) => format!("model with {} meshes", m.meshes.len()),
            _ => "another asset kind".to_owned(),
        });
    }
    Ok(detail.join(", "))
}

/// One JSON-RPC session with the project's MCP tools, in this process.
struct Mcp {
    server: atlas_mcp::server::Server<CmdTools>,
    next: u64,
    calls: u32,
}

impl Mcp {
    fn open(dir: &Path) -> Result<Self> {
        let mut server =
            atlas_mcp::server::Server::new(CmdTools::new(dir, CmdTools::agent_grants())?);
        let init = r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"atlas-gate-a","version":"1"}}}"#;
        server
            .handle_line(init)
            .ok_or_else(|| stage_error("edit", "no reply to initialize"))?;
        Ok(Self {
            server,
            next: 1,
            calls: 0,
        })
    }

    /// Calls a tool; the `structuredContent` of its result, or the code it refused with.
    fn call(&mut self, tool: &str, arguments: &str) -> Result<Json> {
        self.next += 1;
        self.calls += 1;
        let line = format!(
            r#"{{"jsonrpc":"2.0","id":{},"method":"tools/call","params":{{"name":"{tool}","arguments":{arguments}}}}}"#,
            self.next
        );
        let reply = self
            .server
            .handle_line(&line)
            .ok_or_else(|| stage_error("edit", format!("no reply to {tool}")))?;
        let json = atlas_mcp::parse(&reply)?;
        let result = json
            .get("result")
            .ok_or_else(|| stage_error("edit", format!("{tool}: {reply}")))?;
        let content = result
            .get("structuredContent")
            .cloned()
            .unwrap_or(Json::Null);
        if result.get("isError") == Some(&Json::Bool(true)) {
            return Err(stage_error(
                "edit",
                format!("{tool} {arguments} refused: {reply}"),
            ));
        }
        Ok(content)
    }

    fn run(&mut self, command: &str, args: &str) -> Result<Json> {
        self.call(
            "cmd.run",
            &format!(r#"{{"command":"{command}","args":{args}}}"#),
        )
    }
}

fn str_at<'a>(json: &'a Json, path: &[&str]) -> Option<&'a str> {
    let mut at = json;
    for key in path {
        at = at.get(key)?;
    }
    match at {
        Json::Str(s) => Some(s),
        _ => None,
    }
}

fn edit(ctx: &Ctx) -> Result<String> {
    let mut mcp = Mcp::open(&ctx.dir)?;
    mcp.run("project.open", r#"{"path":"."}"#)?;
    mcp.run("scene.open", "{}")?;
    let ground = mcp.run(
        "scene.entity.create",
        r#"{"name":"Ground","fields":{"transform":{"position":[0.0,-0.5,0.0]}}}"#,
    )?;
    let ground = str_at(&ground, &["value", "id"])
        .ok_or_else(|| stage_error("edit", "create answered no id"))?
        .to_owned();
    let made = mcp.run(
        "scene.entity.create",
        &format!(
            r#"{{"name":"Crate","parent":"{ground}","fields":{{"transform":{{"position":[0.0,1.0,0.0]}}}}}}"#
        ),
    )?;
    let crate_id = str_at(&made, &["value", "id"])
        .ok_or_else(|| stage_error("edit", "create answered no id"))?
        .to_owned();
    mcp.run(
        "scene.entity.set",
        &format!(r#"{{"id":"{crate_id}","path":"transform.position","value":[1.0,1.0,0.0]}}"#),
    )?;
    mcp.run(
        "scene.entity.create",
        r#"{"name":"Tower","fields":{"transform":{"position":[-2.0,1.0,0.0]},"Mesh":{"path":"assets/tri.gltf","texture":"assets/rock.png","color":[]}}}"#,
    )?;
    let copy = mcp.run(
        "scene.entity.duplicate",
        &format!(r#"{{"id":"{crate_id}"}}"#),
    )?;
    let copy = str_at(&copy, &["value", "id"])
        .ok_or_else(|| stage_error("edit", "duplicate answered no id"))?
        .to_owned();
    let renamed = mcp.run(
        "scene.entity.rename",
        &format!(r#"{{"id":"{copy}","name":"Crate B"}}"#),
    )?;
    let undo = str_at(&renamed, &["undo"])
        .ok_or_else(|| stage_error("edit", "rename gave no undo id"))?
        .to_owned();
    mcp.call("cmd.undo", &format!(r#"{{"undo":"{undo}"}}"#))?;
    mcp.call("cmd.redo", "{}")?;
    mcp.run("scene.claim", &format!(r#"{{"id":"{ground}","ms":60000}}"#))?;
    mcp.run("scene.release", &format!(r#"{{"id":"{ground}"}}"#))?;
    mcp.run("project.save", "{}")?;
    let found = mcp.run("scene.find", "{}")?;
    let count = match found.get("value").and_then(|v| v.get("count")) {
        Some(Json::Int(n)) => *n,
        _ => -1,
    };
    // The four made here and the template's five.
    if count != 9 {
        return Err(stage_error(
            "edit",
            format!("expected 9 entities, found {count}"),
        ));
    }
    Ok(format!(
        "{} MCP calls: create (a Crate and a Tower with a Mesh), set, duplicate, rename, undo, redo, claim, release, save; 9 entities",
        mcp.calls
    ))
}

pub(super) fn cli(ctx: &Ctx, verb: &str) -> Result<String> {
    let out = atlas_cli::execute(
        &[verb.to_owned(), ctx.dir.to_string_lossy().into_owned()],
        &ctx.dir,
    );
    if out.code != 0 {
        let mut text = out.stdout;
        text.extend(out.stderr);
        return Err(ctx.error(verb, text.join(" | ")));
    }
    Ok(out.stdout.last().cloned().unwrap_or_default())
}

fn run(ctx: &mut Ctx) -> Result<String> {
    let (hash, how) = match &ctx.runner {
        Some(exe) => {
            let out = crate::child::command(exe)
                .arg("run")
                .arg(&ctx.dir)
                .arg("--frames")
                .arg(FRAMES.to_string())
                .output()
                .map_err(|e| stage_error("run", format!("{}: {}", exe.display(), e.kind())))?;
            let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
            if !out.status.success() {
                let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
                return Err(stage_error("run", format!("{stdout} {stderr}")));
            }
            let hash = stdout
                .lines()
                .last()
                .and_then(|l| l.rsplit_once("result "))
                .map(|(_, h)| h.trim().to_owned())
                .ok_or_else(|| stage_error("run", format!("no result line in {stdout}")))?;
            (hash, "child process")
        }
        None => (
            atlas_cli::run::run_project(&ctx.dir, FRAMES)?
                .hash
                .to_string(),
            "in process",
        ),
    };
    ctx.compare("run", &hash)?;
    Ok(format!("{FRAMES} ticks headless ({how}), result {hash}"))
}

fn options() -> SessionOptions {
    SessionOptions {
        size: PICTURE,
        scale: 1.0,
        lang: Lang::En,
        theme: ThemeChoice::Dark,
    }
}

pub(super) fn open_studio(ctx: &Ctx, stage: &str) -> Result<Session<Studio>> {
    let mut session = Session::studio(ctx.text.clone(), &options());
    session
        .app_mut()
        .open(&ctx.dir)
        .map_err(|e| ctx.error(stage, e.to_string()))?;
    session.settle();
    session.settle();
    Ok(session)
}

fn names(session: &Session<Studio>) -> Vec<String> {
    session
        .app()
        .shared()
        .project
        .as_ref()
        .and_then(|p| p.scene())
        .map(|s| {
            s.entities()
                .iter()
                .map(|e| e.name.clone().unwrap_or_default())
                .collect()
        })
        .unwrap_or_default()
}

fn live(ctx: &Ctx, studio: &mut Option<Session<Studio>>) -> Result<String> {
    let mut session = open_studio(ctx, "live")?;
    let agent = Actor::agent(AGENT)?;
    let target = session
        .app()
        .shared()
        .project
        .as_ref()
        .and_then(|p| p.scene())
        .and_then(|s| {
            s.entities()
                .iter()
                .find(|e| e.name.as_deref() == Some("Ground"))
        })
        .map(|e| e.id.clone())
        .ok_or_else(|| stage_error("live", "no Ground entity"))?;
    let before = session.app().shared().view.generation();
    {
        let p = session
            .app_mut()
            .shared_mut()
            .project
            .as_mut()
            .ok_or_else(|| stage_error("live", "no project"))?;
        p.grant_edit(&agent);
        p.run_as(
            &agent,
            "scene.entity.rename",
            obj(&[("id", text(&target)), ("name", text("Floor"))]),
        )?;
    }
    session.frame(&[], Duration::from_millis(16));
    let shown = Studio::hierarchy_names(session.host().tree());
    if !shown.iter().any(|n| n == "Floor") {
        return Err(stage_error(
            "live",
            format!("the hierarchy shows {shown:?} after one frame"),
        ));
    }
    if session.app().shared().view.generation() == before {
        return Err(stage_error("live", "the viewport did not see the change"));
    }
    *studio = Some(session);
    Ok("an agent rename reached the hierarchy and the viewport in one frame".to_owned())
}

fn save(ctx: &mut Ctx, studio: &mut Option<Session<Studio>>) -> Result<String> {
    let session = studio
        .as_mut()
        .ok_or_else(|| stage_error("save", "the Studio is not open"))?;
    let shared = session.app_mut().shared_mut();
    let target = shared
        .project
        .as_ref()
        .and_then(|p| p.scene())
        .and_then(|s| {
            s.entities()
                .iter()
                .find(|e| e.name.as_deref() == Some("Crate"))
        })
        .map(|e| e.id.clone())
        .ok_or_else(|| stage_error("save", "no Crate entity"))?;
    shared.run(
        "scene.entity.rename",
        obj(&[("id", text(&target)), ("name", text("Crate A"))]),
    )?;
    let project = shared
        .project
        .as_mut()
        .ok_or_else(|| stage_error("save", "no project"))?;
    if !project.save()? {
        return Err(stage_error("save", "nothing was written"));
    }
    let hash = content_hash(&ctx.dir)?;
    ctx.compare("content", &hash)?;
    Ok(format!("Studio rename and save, content {hash}"))
}

fn reopen(ctx: &Ctx, studio: &mut Option<Session<Studio>>) -> Result<String> {
    let before = studio.as_ref().map(names).unwrap_or_default();
    *studio = None;
    let session = open_studio(ctx, "reopen")?;
    let after = names(&session);
    if after != before {
        return Err(stage_error(
            "reopen",
            format!("{before:?} became {after:?}"),
        ));
    }
    let hash = content_hash(&ctx.dir)?;
    let saved = ctx
        .computed
        .iter()
        .find(|(k, _)| k == "content")
        .map(|(_, v)| v.clone())
        .unwrap_or_default();
    if hash != saved {
        return Err(stage_error(
            "reopen",
            format!("content {hash} differs from the saved {saved}"),
        ));
    }
    *studio = Some(session);
    Ok(format!("same entities {after:?}, same content hash"))
}

fn screenshot(ctx: &Ctx, studio: &mut Option<Session<Studio>>) -> Result<String> {
    let session = studio
        .as_mut()
        .ok_or_else(|| stage_error("screenshot", "the Studio is not open"))?;
    session.settle();
    let shared = session.app().shared();
    let parts = shared
        .view
        .draw
        .items()
        .filter(|i| matches!(i.shape, Shape::Model { .. }))
        .count();
    if parts == 0 {
        return Err(stage_error(
            "screenshot",
            format!(
                "the viewport has no imported model part; console: {:?}",
                shared
                    .diagnostics
                    .iter()
                    .map(|d| &d.message)
                    .collect::<Vec<_>>()
            ),
        ));
    }
    let png = crate::cli::picture(session, Some(crate::viewport::composite::fake_view))
        .map_err(|e| stage_error("screenshot", e))?;
    let gpu = super::gpu::model_picture(&ctx.dir, session, ctx.update)?;
    if ctx.update {
        atlas_core::fs::write_atomically(Path::new(GOLDEN_PATH), &png)
            .map_err(|e| stage_error("screenshot", format!("cannot write the golden: {e}")))?;
        return Ok(format!("golden rewritten; {gpu}"));
    }
    if png != GOLDEN {
        let actual = ctx.dir.with_file_name("gate_a_studio.actual.png");
        let _ = std::fs::write(&actual, &png);
        return Err(stage_error(
            "screenshot",
            format!(
                "the picture differs from tests/golden/gate_a_studio.png; actual: {}",
                actual.display()
            ),
        ));
    }
    Ok(format!(
        "{}x{} matches the golden; the viewport holds {parts} imported model part (the 3D pass of this picture is a stand-in); {gpu}",
        PICTURE.0, PICTURE.1
    ))
}

/// SHA-256 of every project file outside `.atlas`, by relative path in order.
pub(crate) fn content_hash(dir: &Path) -> Result<String> {
    fn walk(dir: &Path, prefix: &str, out: &mut Vec<(String, Vec<u8>)>) -> std::io::Result<()> {
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if prefix.is_empty() && name == ".atlas" {
                continue;
            }
            let relative = format!("{prefix}{name}");
            if entry.file_type()?.is_dir() {
                walk(&entry.path(), &format!("{relative}/"), out)?;
            } else {
                out.push((relative, std::fs::read(entry.path())?));
            }
        }
        Ok(())
    }
    let mut files = Vec::new();
    walk(dir, "", &mut files)
        .map_err(|e| stage_error("save", format!("cannot read the project: {}", e.kind())))?;
    files.sort();
    let mut sha = Sha256::new();
    for (path, bytes) in &files {
        sha.update(&(path.len() as u64).to_le_bytes());
        sha.update(path.as_bytes());
        sha.update(&(bytes.len() as u64).to_le_bytes());
        sha.update(bytes);
    }
    Ok(atlas_history::Hash::from_bytes(sha.finish()).to_string())
}
