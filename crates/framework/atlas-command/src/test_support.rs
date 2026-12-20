//! Fake commands over a tiny document, shared by the tests.

use atlas_core::AtlasError;
use atlas_reflect::Value;

use crate::{
    Actor, CommandSpec, Dispatcher, Done, Field, Grants, HostKind, Registry, Request, Schema, Tier,
};

/// The fake project state.
#[derive(Debug, Default, PartialEq)]
pub struct Doc {
    pub items: Vec<String>,
}

pub fn name_args(name: &str) -> Value {
    Value::Struct(vec![("name".into(), Value::Str(name.into()))])
}

pub fn empty() -> Value {
    Value::Struct(vec![])
}

fn name_schema() -> Schema {
    Schema::Object(vec![Field::required("name", Schema::Str)])
}

pub fn registry() -> Registry<Doc> {
    let mut r = Registry::<Doc>::new();
    let add = CommandSpec::new(
        "doc.add",
        "Add an item to the document",
        Tier::Edit,
        name_schema(),
        Schema::Int,
        name_args("a"),
    )
    .undoable()
    .remote();
    r.register(add, |doc, args| {
        let name = args
            .field("name")
            .and_then(|v| {
                if let Value::Str(s) = v {
                    Some(s.clone())
                } else {
                    None
                }
            })
            .unwrap_or_default();
        if name == "boom" {
            return Err(AtlasError::InvalidArgument("boom".into()));
        }
        doc.items.push(name);
        let n = i64::try_from(doc.items.len()).unwrap_or(0);
        Ok(Done::with_inverse(Value::Int(n), |doc: &mut Doc| {
            doc.items.pop();
            Ok(())
        }))
    })
    .unwrap();
    let count = CommandSpec::new(
        "doc.count",
        "Count the items",
        Tier::Read,
        Schema::Object(vec![]),
        Schema::Int,
        empty(),
    )
    .remote();
    r.register(count, |doc, _| {
        Ok(Done::new(Value::Int(
            i64::try_from(doc.items.len()).unwrap_or(0),
        )))
    })
    .unwrap();
    let focus = CommandSpec::new(
        "view.focus",
        "Focus the camera on the selection",
        Tier::Read,
        Schema::Object(vec![]),
        Schema::Bool,
        empty(),
    )
    .editor_only();
    r.register(focus, |_, _| Ok(Done::new(Value::Bool(true))))
        .unwrap();
    let build = CommandSpec::new(
        "build.run",
        "Build the project",
        Tier::Run,
        Schema::Object(vec![]),
        Schema::Bool,
        empty(),
    );
    r.register(build, |_, _| Ok(Done::new(Value::Bool(true))))
        .unwrap();
    let wipe = CommandSpec::new(
        "doc.wipe",
        "Delete every item",
        Tier::Dangerous,
        Schema::Object(vec![]),
        Schema::Int,
        empty(),
    )
    .undoable();
    r.register(wipe, |doc, _| {
        let old = std::mem::take(&mut doc.items);
        let n = i64::try_from(old.len()).unwrap_or(0);
        Ok(Done::with_inverse(Value::Int(n), move |doc: &mut Doc| {
            doc.items = old;
            Ok(())
        }))
    })
    .unwrap();
    let bad = CommandSpec::new(
        "doc.liar",
        "Answers with the wrong type",
        Tier::Read,
        Schema::Object(vec![]),
        Schema::Int,
        empty(),
    );
    r.register(bad, |_, _| Ok(Done::new(Value::Str("no".into()))))
        .unwrap();
    r
}

pub fn dispatcher(grants: Grants) -> Dispatcher<Doc> {
    let mut d = Dispatcher::new(registry(), HostKind::Headless);
    d.set_default_grants(grants);
    d
}

pub fn ana() -> Actor {
    Actor::person("ana").unwrap()
}

pub fn bot() -> Actor {
    Actor::agent("bot-1").unwrap()
}

pub fn add(name: &str) -> Request {
    Request::new("doc.add", name_args(name))
}
