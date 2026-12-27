//! Test rig for the scene commands: a project folder, a dispatcher, a host and two actors.

use atlas_command::{
    Actor, BatchMode, Dispatcher, Grants, HostKind, Registry, Request, RunResult, Step, Tier,
};
use atlas_core::Result;
use atlas_reflect::Value;

use crate::testutil::Scratch;
use crate::{register, ComponentTypes, ProjectHost, Session};

/// Component types of the tests.
#[derive(Default)]
pub(crate) struct Health {
    hp: i32,
    regen: f32,
}
atlas_reflect::reflect!(Health {
    hp: i32,
    regen: f32
});

#[derive(Default)]
pub(crate) struct Tag {
    label: String,
}
atlas_reflect::reflect!(Tag { label: String });

fn component_types() -> ComponentTypes {
    let mut types = ComponentTypes::default();
    types.register::<Health>().register::<Tag>();
    types
}

/// A scene with comments, a hand layout and a parent relation.
pub(crate) const SCENE: &str = "//! atlas scene 1
// The arena scene.
{
  // the things in the arena
  entities: [
    // the floor
    { id: \"ent_floor1\", name: \"Floor\", hp: 10 },
    { id: \"ent_light\", name: \"Light\" }, // above it
  ],
  relations: [
    { kind: \"parent\", from: \"ent_light\", to: \"ent_floor1\" },
  ],
}
";

pub(crate) const SCENE_PATH: &str = "scenes/main.atl";

pub(crate) fn text(s: &str) -> Value {
    Value::Str(s.to_owned())
}

pub(crate) fn obj(fields: &[(&str, Value)]) -> Value {
    Value::Struct(
        fields
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect(),
    )
}

pub(crate) fn code<T>(result: &Result<T>) -> String {
    match result {
        Ok(_) => "ok".to_owned(),
        Err(error) => error.code().to_string(),
    }
}

pub(crate) type Res = Result<RunResult>;

pub(crate) struct Rig {
    pub(crate) dir: Scratch,
    pub(crate) d: Dispatcher<ProjectHost>,
    pub(crate) host: ProjectHost,
    pub(crate) ana: Actor,
    pub(crate) bob: Actor,
    pub(crate) studio: Actor,
}

impl Rig {
    /// A project whose entry scene holds [`SCENE`], opened with the scene open.
    pub(crate) fn new() -> Self {
        Self::with_scene(SCENE)
    }

    pub(crate) fn with_scene(scene: &str) -> Self {
        let dir = Scratch::project("arena");
        std::fs::create_dir_all(dir.path().join("scenes")).unwrap();
        std::fs::write(dir.path().join(SCENE_PATH), scene).unwrap();
        let session = Session::open(dir.path()).unwrap();
        Self::from_session(dir, session)
    }

    pub(crate) fn from_session(dir: Scratch, session: Session) -> Self {
        let mut registry = Registry::new();
        register(&mut registry).unwrap();
        let mut d = Dispatcher::new(registry, HostKind::Headless);
        d.set_default_grants(Grants::read_only().with(Tier::Edit));
        let mut rig = Self {
            dir,
            d,
            host: ProjectHost {
                session: Some(session),
                components: component_types(),
                ..ProjectHost::default()
            },
            ana: Actor::agent("ana").unwrap(),
            bob: Actor::agent("bob").unwrap(),
            studio: Actor::person("studio").unwrap(),
        };
        rig.run("scene.open", &[]).unwrap();
        rig
    }

    pub(crate) fn run_as(
        &mut self,
        actor: &Actor,
        id: &str,
        args: &[(&str, Value)],
    ) -> Result<RunResult> {
        self.d
            .run(&mut self.host, actor, &Request::new(id, obj(args)))
    }

    pub(crate) fn run(&mut self, id: &str, args: &[(&str, Value)]) -> Result<RunResult> {
        let ana = self.ana.clone();
        self.run_as(&ana, id, args)
    }

    pub(crate) fn batch(&mut self, steps: &[Step], mode: BatchMode) -> Result<()> {
        let ana = self.ana.clone();
        self.d
            .batch(&mut self.host, &ana, steps, mode, false)
            .map(|_| ())
    }

    pub(crate) fn undo(&mut self, actor: &Actor, undo_id: &str) -> Result<()> {
        self.d.undo(&mut self.host, actor, undo_id)
    }

    pub(crate) fn session(&self) -> &Session {
        self.host.session.as_ref().unwrap()
    }

    /// The text of the open entry scene.
    pub(crate) fn scene_text(&self) -> String {
        self.session().scene(SCENE_PATH).unwrap().text().to_owned()
    }

    pub(crate) fn revision(&self) -> u64 {
        self.session().scene(SCENE_PATH).unwrap().revision()
    }

    pub(crate) fn file_text(&self) -> String {
        std::fs::read_to_string(self.dir.path().join(SCENE_PATH)).unwrap()
    }

    /// Creates an entity and returns its id.
    pub(crate) fn create(&mut self, name: &str) -> String {
        let done = self
            .run("scene.entity.create", &[("name", text(name))])
            .unwrap();
        match done.value.field("id") {
            Some(Value::Str(id)) => id.clone(),
            other => panic!("no id in {other:?}"),
        }
    }
}

/// The ids of the `entities` rows of a `scene.find` result, in order.
pub(crate) fn find_ids(rig: &mut Rig) -> Vec<String> {
    let found = rig.run("scene.find", &[]).unwrap();
    match found.value.field("entities") {
        Some(Value::List(rows)) => rows
            .iter()
            .filter_map(|r| match r.field("id") {
                Some(Value::Str(id)) => Some(id.clone()),
                _ => None,
            })
            .collect(),
        other => panic!("no entities: {other:?}"),
    }
}

/// A list of texts of a result field.
pub(crate) fn texts(value: &Value, name: &str) -> Vec<String> {
    match value.field(name) {
        Some(Value::List(items)) => items
            .iter()
            .filter_map(|i| match i {
                Value::Str(s) => Some(s.clone()),
                _ => None,
            })
            .collect(),
        other => panic!("no list {name}: {other:?}"),
    }
}

/// What lies between the longest common prefix and suffix of two texts: (in `a`, in `b`).
pub(crate) fn middle(a: &str, b: &str) -> (String, String) {
    let prefix = a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count();
    let max = a.len().min(b.len()) - prefix;
    let suffix = a
        .bytes()
        .rev()
        .zip(b.bytes().rev())
        .take(max)
        .take_while(|(x, y)| x == y)
        .count();
    (
        a[prefix..a.len() - suffix].to_owned(),
        b[prefix..b.len() - suffix].to_owned(),
    )
}

/// The ids of the `entities` rows of a `scene.find` result.
pub(crate) fn texts_of_ids(value: &Value) -> Vec<String> {
    match value.field("entities") {
        Some(Value::List(rows)) => rows
            .iter()
            .filter_map(|r| match r.field("id") {
                Some(Value::Str(id)) => Some(id.clone()),
                _ => None,
            })
            .collect(),
        other => panic!("no entities: {other:?}"),
    }
}
