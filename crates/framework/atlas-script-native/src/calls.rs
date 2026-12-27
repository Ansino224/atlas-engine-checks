//! The engine calls as a module makes them: found once by name and shape when it loads, then made
//! by number with values of a few kinds. The rows are those of every script language
//! ([`CALLS`]), so a new row reaches a module with nothing to write here.

use atlas_core::{err, AtlasError, Result};
use atlas_lang::{Type, Value};
use atlas_script::{one_nan, Call, Param, CALLS};

use crate::errors::BAD_CALL;

/// A value on its way in or out of a call. A real number is always an `f64`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Given<'a> {
    /// A real number.
    Number(f64),
    /// A whole number, an entity among them.
    Whole(i64),
    /// Yes or no.
    YesNo(bool),
    /// A text or a name.
    Text(&'a str),
    /// What an engine call gave to name something later (a sound).
    Handle(u64),
}

impl<'a> Given<'a> {
    /// The answer `value` of a call.
    #[must_use]
    pub fn of(value: &'a Value) -> Self {
        match value {
            Value::Bool(flag) => Self::YesNo(*flag),
            Value::I32(whole) => Self::Whole(i64::from(*whole)),
            Value::I64(whole) => Self::Whole(*whole),
            Value::U32(whole) => Self::Whole(i64::from(*whole)),
            Value::U64(handle) => Self::Handle(*handle),
            Value::F32(number) => Self::Number(one_nan(f64::from(*number))),
            Value::F64(number) => Self::Number(*number),
            Value::Str(text) => Self::Text(text),
        }
    }

    /// Its kind, as a refusal says it.
    fn kind(&self) -> &'static str {
        match self {
            Self::Number(_) => "a number",
            Self::Whole(_) => "a whole number",
            Self::YesNo(_) => "a yes or no",
            Self::Text(_) => "a text",
            Self::Handle(_) => "a handle",
        }
    }
}

/// The word of a shape for a value of type `ty`.
const fn word(ty: Type) -> &'static str {
    match ty {
        Type::Bool => "bool",
        Type::I32 => "i32",
        Type::I64 => "i64",
        Type::U32 => "u32",
        Type::U64 => "u64",
        Type::F32 => "f32",
        Type::F64 => "f64",
        Type::Str => "text",
    }
}

/// The word of a shape for an argument.
pub(crate) const fn param_word(param: Param) -> &'static str {
    match param {
        Param::Name => "name",
        Param::Layers => "layers",
        Param::Value(ty) => word(ty),
    }
}

/// The shape of `call`: the words of its arguments and of its answer, as `name,f64>bool`. Two
/// forms of a call have two shapes.
#[must_use]
pub fn shape(call: &Call) -> String {
    let takes: Vec<&str> = call.params.iter().map(|p| param_word(p.takes)).collect();
    format!("{}>{}", takes.join(","), call.ret.map_or("", word))
}

/// The number of the call `name` (its grouped name, `input.pressed`) with this shape, for
/// [`call_at`]; 0 when the engine has none.
#[must_use]
pub fn find_call(name: &str, of: &str) -> u32 {
    let is = |call: &Call| call.name == name && shape(call) == of;
    let place = CALLS.iter().position(is);
    let number = place.and_then(|place| u32::try_from(place + 1).ok());
    number.unwrap_or_default()
}

/// The call of a number [`find_call`] gave.
#[must_use]
pub fn call_at(number: u32) -> Option<&'static Call> {
    CALLS.get(usize::try_from(number).ok()?.checked_sub(1)?)
}

/// The refusal of `call`, which was asked for with something it does not take.
#[cold]
pub(crate) fn refused(call: &str, what: impl std::fmt::Display) -> AtlasError {
    err!(BAD_CALL, call = call, what = what)
}

/// Puts the arguments `given` of `call` into `names` and `values`, as the function of the row
/// takes them.
///
/// # Errors
/// `ATL-CAPI-0006` for a wrong count, an argument of another kind or one past its type.
pub fn arguments(
    call: &Call,
    given: &[Given<'_>],
    names: &mut Vec<String>,
    values: &mut Vec<Value>,
) -> Result<()> {
    let takes = call.params.len();
    if given.len() != takes {
        let what = format!("it takes {takes} arguments and got {}", given.len());
        return Err(refused(call.name, what));
    }
    values.clear();
    let mut used = 0;
    for (arg, given) in call.params.iter().zip(given) {
        let value = match (arg.takes, *given) {
            (Param::Name | Param::Layers, Given::Text(text)) => {
                // The room of the texts is used again from call to call.
                if let Some(name) = names.get_mut(used) {
                    name.clear();
                    name.push_str(text);
                } else {
                    names.push(text.to_owned());
                }
                used += 1;
                continue;
            }
            (Param::Value(Type::Bool), Given::YesNo(flag)) => Some(Value::Bool(flag)),
            (Param::Value(Type::I32), Given::Whole(whole)) => {
                i32::try_from(whole).ok().map(Value::I32)
            }
            (Param::Value(Type::I64), Given::Whole(whole)) => Some(Value::I64(whole)),
            (Param::Value(Type::U32), Given::Whole(whole)) => {
                u32::try_from(whole).ok().map(Value::U32)
            }
            (Param::Value(Type::U64), Given::Handle(handle)) => Some(Value::U64(handle)),
            (Param::Value(Type::F32), Given::Number(x)) => Some(Value::F32(x as f32)),
            (Param::Value(Type::F64), Given::Number(x)) => Some(Value::F64(one_nan(x))),
            (Param::Value(Type::Str), Given::Text(text)) => Some(Value::Str(text.into())),
            _ => None,
        };
        let Some(value) = value else {
            let (got, takes) = (given.kind(), param_word(arg.takes));
            let what = format!("`{}` is a {takes} and got {got} it cannot hold", arg.name);
            return Err(refused(call.name, what));
        };
        values.push(value);
    }
    names.truncate(used);
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use atlas_lang::Value;
    use atlas_script::CALLS;

    use super::{arguments, call_at, find_call, shape, Given};

    #[test]
    fn every_call_has_a_name_and_shape_of_its_own() {
        let mut seen = BTreeSet::new();
        for (place, call) in CALLS.iter().enumerate() {
            assert!(call.name.contains('.'), "{} has no group", call.flat);
            let of = shape(call);
            assert!(seen.insert((call.name, of.clone())), "{} {of}", call.name);
            let number = find_call(call.name, &of);
            assert_eq!(number as usize, place + 1);
            assert_eq!(call_at(number).map(|found| found.flat), Some(call.flat));
        }
        assert!(find_call("input.pressed", "name>bool") > 0);
        for (name, of) in [
            ("input.pressed", "name>f64"),
            ("input.pressed", ""),
            // The flat name is no name here.
            ("action_pressed", "name>bool"),
            ("", ">"),
        ] {
            assert_eq!(find_call(name, of), 0, "{name} {of}");
        }
        assert!(call_at(0).is_none() && call_at(u32::MAX).is_none());
        assert!(call_at(u32::try_from(CALLS.len()).unwrap() + 1).is_none());
    }

    #[test]
    fn arguments_go_where_the_row_takes_them_or_are_refused() {
        let call = |name, of| call_at(find_call(name, of)).unwrap();
        let (mut names, mut values) = (vec!["old".to_owned(); 3], vec![Value::Bool(true)]);
        let set = call("values.set_number", "name,f64>bool");
        let given = [Given::Text("score"), Given::Number(2.5)];
        arguments(set, &given, &mut names, &mut values).unwrap();
        assert_eq!(
            (&names[..], &values[..]),
            (&["score".to_owned()][..], &[Value::F64(2.5)][..])
        );

        let mut wrong = |name, of, given: &[Given<'_>], says: &str| {
            let error = arguments(call(name, of), given, &mut names, &mut values);
            let said = error.unwrap_err().to_string();
            assert!(
                said.starts_with("ATL-CAPI-0006") && said.contains(says),
                "{said}"
            );
        };
        wrong("values.set_number", "name,f64>bool", &[], "2 arguments");
        let swapped = [Given::Number(2.5), Given::Text("score")];
        wrong("values.set_number", "name,f64>bool", &swapped, "`name`");
        let far = [Given::Whole(i64::from(i32::MAX) + 1)];
        wrong("math.abs", "i32>i32", &far, "`value`");
        wrong("math.abs", "f64>f64", &[Given::Whole(1)], "a whole number");
        wrong("sound.stop", "u64>", &[Given::Whole(1)], "`handle`");
    }

    #[test]
    fn an_answer_is_of_one_of_the_five_kinds() {
        let text = Value::Str("é".into()); // lang-ignore
        assert_eq!(Given::of(&text), Given::Text("é")); // lang-ignore
        assert_eq!(Given::of(&Value::I32(-3)), Given::Whole(-3));
        assert_eq!(
            Given::of(&Value::U32(u32::MAX)),
            Given::Whole(4_294_967_295)
        );
        assert_eq!(Given::of(&Value::U64(u64::MAX)), Given::Handle(u64::MAX));
        assert_eq!(Given::of(&Value::F32(0.5)), Given::Number(0.5));
        assert_eq!(Given::of(&Value::Bool(true)), Given::YesNo(true));
    }
}
