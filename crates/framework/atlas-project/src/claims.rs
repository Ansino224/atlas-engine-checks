//! Claims: an actor holds an entity, or an entity and everything under it, until a time on the
//! host clock. Another actor's mutating command on a claimed place is refused with a coded
//! error that names the holder and the expiry; an agent meeting the person's claim gets
//! `ATL-COLLAB-0001` with the time to retry after (the person wins). Reads are never blocked. A
//! claim is session state, not part of the scene text.

use std::collections::BTreeSet;

use atlas_command::{Actor, ActorKind, CommandSpec, Done, Field, Registry, Schema, Tier};
use atlas_core::{err, Result};
use atlas_reflect::Value;

use crate::commands::{shown, ProjectHost};
use crate::errors::{
    BAD_SCENE_EDIT, CLAIM_HELD, NOT_OPEN, NO_SUCH_CLAIM, NO_SUCH_ENTITY, TARGET_IN_USE,
};
use crate::scene::Index;

/// Most live claims one host keeps.
const CLAIMS_MAX: usize = 256; // fixed: bounds what a client can make the session hold
/// Longest claim, in milliseconds of the host clock (one day).
const MS_MAX: i64 = 86_400_000; // fixed: a claim is a short reservation, not a lock

/// A live claim.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClaimInfo {
    /// The scene.
    pub scene: String,
    /// The entity the claim is rooted at.
    pub id: String,
    /// Who holds it.
    pub holder: Actor,
    /// Whether everything under the entity is held too.
    pub subtree: bool,
    /// The host-clock time at which the claim ends.
    pub expires: u64,
}

#[derive(Default)]
pub(crate) struct Claims {
    list: Vec<ClaimInfo>,
}

fn covered(index: &Index, id: &str, subtree: bool) -> BTreeSet<String> {
    if subtree {
        index.subtree(id).into_iter().map(str::to_owned).collect()
    } else {
        BTreeSet::from([id.to_owned()])
    }
}

impl Claims {
    pub(crate) fn live(&self, now: u64) -> Vec<ClaimInfo> {
        self.list
            .iter()
            .filter(|c| c.expires > now)
            .cloned()
            .collect()
    }

    /// Refuses when a live claim of another actor covers any of `region` in the scene at `path`
    /// whose entities are `index` (the open document, or a trial copy of it).
    pub(crate) fn check(
        &self,
        actor: &Actor,
        now: u64,
        (path, index): (&str, &Index),
        region: &[String],
    ) -> Result<()> {
        for claim in &self.list {
            if claim.holder == *actor || claim.expires <= now || claim.scene != path {
                continue;
            }
            let held = covered(index, &claim.id, claim.subtree);
            if !region.iter().any(|id| held.contains(id)) {
                continue;
            }
            // The person wins (design 7.2 rule 2): an agent is told when to retry.
            if claim.holder.kind() == ActorKind::Person && actor.kind() == ActorKind::Agent {
                return Err(err!(
                    TARGET_IN_USE,
                    id = claim.id,
                    holder = claim.holder,
                    retry_after = claim.expires - now
                ));
            }
            return Err(err!(
                CLAIM_HELD,
                id = claim.id,
                holder = claim.holder,
                expires = claim.expires
            ));
        }
        Ok(())
    }
}

impl ProjectHost {
    /// The live claims.
    #[must_use]
    pub fn claims(&self) -> Vec<ClaimInfo> {
        self.co.claims.live(self.co.now)
    }
}

fn text(s: impl Into<String>) -> Value {
    Value::Str(s.into())
}

fn int(n: u64) -> Value {
    Value::Int(i64::try_from(n).unwrap_or(i64::MAX))
}

fn arg<'a>(args: &'a Value, name: &str) -> Option<&'a str> {
    match args.field(name) {
        Some(Value::Str(s)) => Some(s),
        _ => None,
    }
}

fn scene_of(host: &ProjectHost, args: &Value) -> Result<String> {
    let session = host.session.as_ref().ok_or_else(|| err!(NOT_OPEN))?;
    Ok(arg(args, "scene").map_or_else(|| session.manifest().entry_scene.clone(), str::to_owned))
}

fn claim_value(c: &ClaimInfo) -> Value {
    Value::Struct(vec![
        ("id".into(), text(&c.id)),
        ("holder".into(), text(c.holder.to_string())),
        ("subtree".into(), Value::Bool(c.subtree)),
        ("expires".into(), int(c.expires)),
    ])
}

fn spec(
    id: &str,
    summary: &str,
    tier: Tier,
    args: Vec<Field>,
    result: Vec<Field>,
    sample: Value,
) -> CommandSpec {
    let mut fields = vec![Field::optional("scene", Schema::Str)];
    fields.extend(args);
    shown(
        CommandSpec::new(
            id,
            summary,
            tier,
            Schema::Object(fields),
            Schema::Object(result),
            sample,
        )
        .remote(),
    )
}

fn claim_schema() -> Schema {
    Schema::Object(vec![
        Field::required("id", Schema::Str),
        Field::required("holder", Schema::Str),
        Field::required("subtree", Schema::Bool),
        Field::required("expires", Schema::Int),
    ])
}

/// Registers `scene.claim`, `scene.release` and `scene.claims`.
///
/// # Errors
/// A registry error (a duplicate id when registered twice).
pub(crate) fn register(registry: &mut Registry<ProjectHost>) -> Result<()> {
    register_claim(registry)?;
    register_release_and_list(registry)
}

fn register_claim(registry: &mut Registry<ProjectHost>) -> Result<()> {
    let claim = spec(
        "scene.claim",
        "Hold an entity (and, by default, everything under it) for ms milliseconds of the host clock; others cannot change it meanwhile",
        Tier::Edit,
        vec![
            Field::required("id", Schema::Str),
            Field::required("ms", Schema::Int),
            Field::optional("subtree", Schema::Bool),
        ],
        vec![
            Field::required("scene", Schema::Str),
            Field::required("id", Schema::Str),
            Field::required("holder", Schema::Str),
            Field::required("subtree", Schema::Bool),
            Field::required("expires", Schema::Int),
        ],
        Value::Struct(vec![("id".into(), text("ent_floor1")), ("ms".into(), Value::Int(5000))]),
    );
    registry.register(claim, |host, args| {
        let scene = scene_of(host, args)?;
        let wanted = arg(args, "id").unwrap_or_default();
        let ms = match args.field("ms") {
            Some(Value::Int(n)) if (1..=MS_MAX).contains(n) => n.unsigned_abs(),
            _ => {
                return Err(err!(
                    BAD_SCENE_EDIT,
                    reason = format!("`ms` is 1 to {MS_MAX}")
                ))
            }
        };
        let subtree = !matches!(args.field("subtree"), Some(Value::Bool(false)));
        let session = host.session.as_mut().ok_or_else(|| err!(NOT_OPEN))?;
        let doc = session.scene_checked(&scene)?;
        let id = doc
            .resolve(wanted)
            .map(|r| r.id.clone())
            .ok_or_else(|| err!(NO_SUCH_ENTITY, id = wanted))?;
        let actor = host.co.caller()?;
        let now = host.co.now;
        let region: Vec<String> = covered(&doc.index, &id, subtree).into_iter().collect();
        host.co
            .claims
            .check(&actor, now, (&scene, &doc.index), &region)?;
        let list = &mut host.co.claims.list;
        list.retain(|c| c.expires > now && !(c.holder == actor && c.scene == scene && c.id == id));
        if list.len() >= CLAIMS_MAX {
            return Err(err!(
                BAD_SCENE_EDIT,
                reason = format!("{CLAIMS_MAX} claims are live already")
            ));
        }
        let info = ClaimInfo {
            scene: scene.clone(),
            id,
            holder: actor,
            subtree,
            expires: now + ms,
        };
        list.push(info.clone());
        let mut fields = vec![("scene".to_owned(), text(scene))];
        if let Value::Struct(more) = claim_value(&info) {
            fields.extend(more);
        }
        Ok(Done::new(Value::Struct(fields)))
    })
}

fn register_release_and_list(registry: &mut Registry<ProjectHost>) -> Result<()> {
    let release = spec(
        "scene.release",
        "Release a claim you hold",
        Tier::Edit,
        vec![Field::required("id", Schema::Str)],
        vec![
            Field::required("scene", Schema::Str),
            Field::required("id", Schema::Str),
        ],
        Value::Struct(vec![("id".into(), text("ent_floor1"))]),
    );
    registry.register(release, |host, args| {
        let scene = scene_of(host, args)?;
        let wanted = arg(args, "id").unwrap_or_default();
        let actor = host.co.caller()?;
        let list = &mut host.co.claims.list;
        let before = list.len();
        list.retain(|c| !(c.holder == actor && c.scene == scene && c.id == wanted));
        if list.len() == before {
            return Err(err!(NO_SUCH_CLAIM, id = wanted));
        }
        Ok(Done::new(Value::Struct(vec![
            ("scene".into(), text(scene)),
            ("id".into(), text(wanted)),
        ])))
    })?;

    let claims = spec(
        "scene.claims",
        "List the live claims of a scene with holder and expiry",
        Tier::Read,
        Vec::new(),
        vec![
            Field::required("scene", Schema::Str),
            Field::required("now", Schema::Int),
            Field::required("claims", Schema::List(Box::new(claim_schema()))),
        ],
        Value::Struct(Vec::new()),
    );
    registry.register(claims, |host, args| {
        let scene = scene_of(host, args)?;
        let now = host.co.now;
        let live = host
            .co
            .claims
            .live(now)
            .iter()
            .filter(|c| c.scene == scene)
            .map(claim_value)
            .collect();
        Ok(Done::new(Value::Struct(vec![
            ("scene".into(), text(scene)),
            ("now".into(), int(now)),
            ("claims".into(), Value::List(live)),
        ])))
    })
}
