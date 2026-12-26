//! What the imports of a program are linked to when it loads: the fields of the components a unit
//! declares, the engine calls, and the ends of a call the program asks for itself.

use std::collections::{BTreeMap, BTreeSet};

use atlas_core::{AtlasError, Result, Severity};
use atlas_lang::{Type, Value};
use atlas_vm::errors::NOT_LINKED;
use atlas_vm::ImportSlot;

use super::host::internal;
use super::{refuse, View};
use crate::errors::{DOES_NOT_FIT, NOT_A_NUMBER};
use crate::{script_category, Bindings, Call, Does, Frame};

/// What an import of the program is linked to.
#[derive(Clone, Debug)]
pub(super) enum Link {
    /// Reads the field at this index of the unit ([`Field`]).
    Get(usize, Type),
    /// Writes the field at this index.
    Set(usize, Nan),
    /// A call that answers what the tick says, asked once for a run ([`ticks`]).
    Tick(TickFn, Vec<String>),
    /// A log line: its level and its category.
    Line(Severity, String),
    /// Any other engine call, with its names.
    Call(&'static Call, Vec<String>),
    /// Ends the call: the program found a value it does not keep, and where it was going.
    Fault(Fault, String),
    /// A field of a component that another unit of the program declares: no function of this
    /// one reaches it.
    Elsewhere,
}

/// What a write does with a `NaN`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Nan {
    /// It is a value like another.
    Kept,
    /// It ends the call.
    Refused,
}

/// Why a program ends its own call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fault {
    /// A `NaN` was on its way out of a calculation.
    NotANumber,
    /// The number, its one argument, does not fit in what was to keep it.
    DoesNotFit,
}

impl Fault {
    /// The refusal of `args` on their way to `what`.
    #[cold]
    pub(super) fn refusal(self, what: &str, args: &[Value]) -> AtlasError {
        let what = ("what", what.to_owned());
        match self {
            Self::NotANumber => refuse(&NOT_A_NUMBER, &[what]),
            Self::DoesNotFit => {
                let value = args.first().map_or_else(String::new, shown);
                refuse(&DOES_NOT_FIT, &[what, ("value", value)])
            }
        }
    }
}

/// A number as a message shows it.
fn shown(value: &Value) -> String {
    match value {
        Value::F64(x) => crate::texts::of_float(*x),
        Value::I64(n) => n.to_string(),
        Value::U64(n) => n.to_string(),
        other => format!("{other:?}"),
    }
}

/// The function of a call of the tick ([`Does::Tick`]).
pub(super) type TickFn = fn(&Frame<'_>, &[String]) -> Value;

/// The answers of the tick by link: `None` for a link of another kind.
pub(super) fn ticks(links: &[Link], frame: &Frame<'_>) -> Vec<Option<Value>> {
    let answer = |link: &Link| match link {
        Link::Tick(answer, names) => Some(answer(frame, names)),
        _ => None,
    };
    links.iter().map(answer).collect()
}

/// The answer of the tick to the link at `index`. A number (`dt`, on the hot path of most
/// scripts) is made here and not copied whole: the machine reads its parts at once, which
/// waits for a copy of both.
#[inline]
pub(super) fn tick_answer(ticks: &[Option<Value>], index: usize) -> Option<Value> {
    match ticks.get(index) {
        Some(Some(Value::F64(number))) => Some(Value::F64(*number)),
        other => other.cloned().flatten(),
    }
}

/// A link before the component fields are numbered: a field access names its view and path.
pub(super) enum Linked {
    Done(Link),
    Get(usize, String, Type),
    Set(usize, String, Type, Nan),
}

/// A component field the script reads or writes, resolved when it loads: the view (parameter)
/// it belongs to and its path, split once.
#[derive(Clone, Debug)]
pub(super) struct Field {
    pub(super) view: usize,
    pub(super) path: String,
    pub(super) segments: Vec<String>,
    /// The type the script has for it.
    pub(super) ty: Type,
}

/// The link of an import: an engine call (`dt`, `action_down:jump`) or a field
/// (`get:Mover.count`, `set:Mover.count`, and `put:Mover.speed` for a write that refuses a
/// `NaN`), or an end of the call (`fault:nan:total`, `fault:fit:an i32`). `None` when nothing
/// provides it.
pub(super) fn link(
    import: &ImportSlot,
    views: &[View],
    declared: &BTreeSet<String>,
    bindings: &Bindings,
) -> Option<Linked> {
    if let Some((call, names)) = bindings.linked(&import.name, &import.params, import.ret) {
        let link = match call.does {
            Does::Tick(answer) => Link::Tick(answer, names),
            Does::Line(level) => {
                match script_category(call.flat, names.first().map(String::as_str)) {
                    Ok(category) => Link::Line(level, category),
                    // A name that is no category is refused when the call is made.
                    Err(_) => Link::Call(call, names),
                }
            }
            _ => Link::Call(call, names),
        };
        return Some(Linked::Done(link));
    }
    let (kind, rest) = import.name.split_once(':')?;
    if kind == "fault" {
        let (fault, what) = fault_of(rest)?;
        let takes = usize::from(fault == Fault::DoesNotFit);
        if import.ret.is_some() || import.params.len() != takes {
            return None;
        }
        return Some(Linked::Done(Link::Fault(fault, what.to_owned())));
    }
    let (component, path) = rest.split_once('.')?;
    let Some(view) = views.iter().position(|v| v.component == component) else {
        return declared
            .contains(component)
            .then_some(Linked::Done(Link::Elsewhere));
    };
    match (kind, import.ret, import.params.as_slice()) {
        ("get", Some(ty), []) => Some(Linked::Get(view, path.to_owned(), ty)),
        ("set", None, [ty]) => Some(Linked::Set(view, path.to_owned(), *ty, Nan::Kept)),
        ("put", None, [ty]) => Some(Linked::Set(view, path.to_owned(), *ty, Nan::Refused)),
        _ => None,
    }
}

/// The refusal of `import`, an end of the call a program asks for (`fault:nan:total`), with its
/// arguments: what a host that answers no other import gives back.
#[must_use]
pub fn fault(import: &str, args: &[Value]) -> AtlasError {
    match import.strip_prefix("fault:").and_then(fault_of) {
        Some((fault, what)) => fault.refusal(what, args),
        None => refuse(&NOT_LINKED, &[("name", import.to_owned())]),
    }
}

/// `nan:total` and `fit:an i32`: why a call ends, and what the value was going to.
fn fault_of(rest: &str) -> Option<(Fault, &str)> {
    let (why, what) = rest.split_once(':')?;
    match why {
        "nan" => Some((Fault::NotANumber, what)),
        "fit" => Some((Fault::DoesNotFit, what)),
        _ => None,
    }
}

/// Numbers the component fields of `linked` in (view, path) order, one entry per field, and
/// gives the links that use them.
pub(super) fn number_fields(linked: Vec<Linked>) -> Result<(Vec<Field>, Vec<Link>)> {
    let mut ids: BTreeMap<(usize, String), (usize, Type)> = BTreeMap::new();
    for l in &linked {
        if let Linked::Get(view, path, ty) | Linked::Set(view, path, ty, _) = l {
            ids.insert((*view, path.clone()), (0, *ty));
        }
    }
    let mut fields = Vec::with_capacity(ids.len());
    for (i, ((view, path), (id, ty))) in ids.iter_mut().enumerate() {
        *id = i;
        fields.push(Field {
            view: *view,
            path: path.clone(),
            segments: path.split('.').map(str::to_owned).collect(),
            ty: *ty,
        });
    }
    let id = |view: usize, path: String| {
        ids.get(&(view, path))
            .map(|(id, _)| *id)
            .ok_or_else(|| internal("a field was not numbered".to_owned()))
    };
    let links = linked
        .into_iter()
        .map(|l| {
            Ok(match l {
                Linked::Done(link) => link,
                Linked::Get(view, path, ty) => Link::Get(id(view, path)?, ty),
                Linked::Set(view, path, _, nan) => Link::Set(id(view, path)?, nan),
            })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok((fields, links))
}
