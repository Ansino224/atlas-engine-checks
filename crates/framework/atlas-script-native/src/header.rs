//! `atlas.h`, written from the table of engine calls: the fixed surface of the C interface and,
//! for each call, a function with its comment. Nobody edits the header by hand: a new row of the
//! table is a new function in it.

use std::fmt::Write as _;

use atlas_core::AtlasError;
use atlas_lang::Type;
use atlas_script::{Arg, Call, Kind, Param, CALLS};

use crate::calls::{param_word, shape};
use crate::{LeafType, ABI_MAJOR, ALIGN, API_LEVEL, MAX_ROWS, NO_ENTITY};

/// What a function of the interface answers: 0 when it went well, else why it did not. The words
/// are in `last_error`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Status {
    /// It went well.
    Ok = 0,
    /// An argument is not what the function takes, or the engine refused the call.
    InvalidArgument = -1,
    /// The engine has no such call.
    NotFound = -2,
    /// A fault of the engine.
    Internal = -6,
    /// Code of the engine or of the module panicked.
    Panic = -7,
    /// The frame has ended.
    StaleHandle = -8,
    /// The frame belongs to another thread, or the call needs a script on one thread.
    Thread = -10,
    /// The module and the engine have other versions of the interface.
    Version = -11,
    /// The script may not make this call.
    Permission = -15,
}

impl Status {
    /// Every status with its name in C and its words.
    pub const ALL: [(Self, &'static str, &'static str); 9] = [
        (Self::Ok, "ATLAS_OK", "It went well."),
        (
            Self::InvalidArgument,
            "ATLAS_ERR_INVALID_ARG",
            "An argument is not what the function takes, or the engine refused the call.",
        ),
        (
            Self::NotFound,
            "ATLAS_ERR_NOT_FOUND",
            "The engine has no such call.",
        ),
        (
            Self::Internal,
            "ATLAS_ERR_INTERNAL",
            "A fault of the engine.",
        ),
        (
            Self::Panic,
            "ATLAS_ERR_PANIC",
            "Code of the engine or of the module panicked.",
        ),
        (
            Self::StaleHandle,
            "ATLAS_ERR_STALE_HANDLE",
            "The frame has ended.",
        ),
        (
            Self::Thread,
            "ATLAS_ERR_THREAD",
            "The frame belongs to another thread, or the call needs a script on one thread.",
        ),
        (
            Self::Version,
            "ATLAS_ERR_VERSION",
            "The module and the engine have other versions of the interface.",
        ),
        (
            Self::Permission,
            "ATLAS_ERR_PERMISSION",
            "The script may not make this call.",
        ),
    ]; // fixed: the numbers are part of the interface; those between are kept for later

    /// The status of a refusal: its code says which.
    #[must_use]
    pub fn of(error: &AtlasError) -> Self {
        let AtlasError::Coded(diagnostic) = error else {
            return match error {
                AtlasError::Internal(_) => Self::Internal,
                AtlasError::NotFound(_) => Self::NotFound,
                _ => Self::InvalidArgument,
            };
        };
        match diagnostic.code.to_string().as_str() {
            "ATL-CAPI-0001" => Self::Version,
            "ATL-CAPI-0014" => Self::NotFound,
            "ATL-CAPI-0007" => Self::StaleHandle,
            "ATL-CAPI-0008" | "ATL-CAPI-0009" => Self::Thread,
            "ATL-SCR-0078" => Self::Permission,
            _ => Self::InvalidArgument,
        }
    }
}

/// The name of a call in C: `atlas_` and its grouped name with `_` for each point. When the name
/// has several forms each one adds what tells it apart: the types of its arguments
/// (`atlas_math_abs_f64`), or their names when the forms take more or fewer
/// (`atlas_character_walk_right_forward`).
#[must_use]
pub fn c_name(call: &Call) -> String {
    let name = call.name.replace('.', "_");
    let forms = CALLS.iter().filter(|other| other.name == call.name);
    if forms.clone().count() == 1 {
        return format!("atlas_{name}");
    }
    let same_count = forms
        .clone()
        .all(|form| form.params.len() == call.params.len());
    let words = call.params.iter().map(|arg| {
        if same_count {
            param_word(arg.takes)
        } else {
            arg.name
        }
    });
    let mut words: Vec<&str> = words.collect();
    // `clamp` of three `f64` is told apart by one.
    words.dedup();
    format!("atlas_{name}_{}", words.join("_"))
}

/// The type of an argument in C and the function that makes a value of it.
fn takes(param: Param) -> (&'static str, &'static str) {
    match param {
        Param::Name | Param::Layers | Param::Value(Type::Str) => ("AtlasStr", "atlas_of_text"),
        Param::Value(Type::Bool) => ("uint8_t", "atlas_of_yes_no"),
        Param::Value(Type::I32) => ("int32_t", "atlas_of_whole"),
        Param::Value(Type::I64) => ("int64_t", "atlas_of_whole"),
        Param::Value(Type::U32) => ("uint32_t", "atlas_of_whole"),
        Param::Value(Type::U64) => ("uint64_t", "atlas_of_handle"),
        Param::Value(Type::F32) => ("float", "atlas_of_number"),
        Param::Value(Type::F64) => ("double", "atlas_of_number"),
    }
}

/// The type of an answer in C, how it is read from the value `out`, and what it is in words.
fn gives(ret: Type) -> (&'static str, &'static str, &'static str) {
    match ret {
        Type::Bool => ("uint8_t", "(uint8_t)out.as.whole", "yes or no, 1 or 0"),
        Type::I32 => ("int32_t", "(int32_t)out.as.whole", "a whole number"),
        Type::I64 => ("int64_t", "out.as.whole", "a whole number"),
        Type::U32 => ("uint32_t", "(uint32_t)out.as.whole", "a whole number"),
        Type::U64 => ("uint64_t", "out.as.handle", "a handle"),
        Type::F32 => ("float", "(float)out.as.number", "a number"),
        Type::F64 => ("double", "out.as.number", "a number"),
        Type::Str => (
            "AtlasStr",
            "atlas_str_of(&out)",
            "a text of the engine, good until the next call has its arguments",
        ),
    }
}

/// What an argument is, in words.
pub(crate) fn meaning(arg: &Arg) -> String {
    let what = match arg.takes {
        Param::Name => "a name",
        Param::Layers => "names of collision layers with commas between, empty for all",
        Param::Value(Type::Str) => "a text",
        Param::Value(Type::Bool) => "yes or no, 1 or 0",
        Param::Value(Type::I32 | Type::I64 | Type::U32) => "a whole number",
        Param::Value(Type::U64) => "a handle",
        Param::Value(Type::F32 | Type::F64) => "a number",
    };
    with_unit(what, arg.unit)
}

/// `what` with its unit, when it has one.
pub(crate) fn with_unit(what: &str, unit: &str) -> String {
    if unit.is_empty() {
        what.to_owned()
    } else {
        format!("{what}, in {unit}")
    }
}

/// On which threads a call may be made, in words.
pub(crate) fn threads(call: &Call) -> &'static str {
    match call.kind() {
        Kind::Pure | Kind::Ordered => "any",
        Kind::Single => "one",
    }
}

/// The length of a line of the header.
const WIDTH: usize = 92; // fixed: a little under a hundred

/// `text` as the lines of a comment, each after ` * `.
fn comment(out: &mut String, text: &str) {
    let mut line = String::from(" *");
    for word in text.split_whitespace() {
        if line.len() + 1 + word.len() > WIDTH {
            let _ = writeln!(out, "{line}");
            line = String::from(" *  ");
        }
        line.push(' ');
        line.push_str(word);
    }
    let _ = writeln!(out, "{line}");
}

/// The comment and the function of one call.
fn function(out: &mut String, place: usize, call: &Call) {
    let name = c_name(call);
    out.push_str("/*\n");
    comment(out, &format!("{}: {}", call.name, call.doc));
    for arg in call.params {
        comment(out, &format!("- {}: {}.", arg.name, meaning(arg)));
    }
    let mut parameters = vec![
        "const AtlasEngine *engine".to_owned(),
        "const AtlasBatch *batch".to_owned(),
    ];
    for arg in call.params {
        parameters.push(format!("{} {}", takes(arg.takes).0, arg.name));
    }
    let answer = call.ret.map(gives);
    if let Some((of, _, words)) = answer {
        comment(out, &format!("- answer: {}.", with_unit(words, call.unit)));
        parameters.push(format!("{of} *answer"));
    }
    comment(
        out,
        match call.kind() {
            Kind::Pure => "Threads: any.",
            Kind::Ordered => {
                "Threads: any. It is done when the batch ends, if the row does not fail."
            }
            Kind::Single => {
                "Threads: one, so a parallel script is refused. The batch ends after this row."
            }
        },
    );
    let _ = writeln!(out, " */");
    let mut line = format!("static inline int32_t {name}(");
    for (at, parameter) in parameters.iter().enumerate() {
        let end = if at + 1 == parameters.len() { ")" } else { "," };
        if line.len() + parameter.len() > WIDTH {
            let _ = writeln!(out, "{}", line.trim_end());
            line = String::from("    ");
        }
        let _ = write!(line, "{parameter}{end} ");
    }
    let _ = writeln!(out, "{}\n{{", line.trim_end());
    let count = call.params.len();
    if count > 0 {
        let _ = writeln!(out, "    AtlasValue args[{count}];");
    }
    if answer.is_some() {
        out.push_str("    AtlasValue out;\n    int32_t status;\n");
    }
    for (at, arg) in call.params.iter().enumerate() {
        let _ = writeln!(
            out,
            "    args[{at}] = {}({});",
            takes(arg.takes).1,
            arg.name
        );
    }
    let args = if count > 0 { "args" } else { "0" };
    let Some((_, read, _)) = answer else {
        let _ = writeln!(
            out,
            "    return atlas_call(engine, batch, {place}, {args}, {count}, 0);\n}}\n"
        );
        return;
    };
    let _ = writeln!(
        out,
        "    status = atlas_call(engine, batch, {place}, {args}, {count}, &out);\n    \
         if (status == ATLAS_OK && answer) *answer = {read};\n    return status;\n}}\n"
    );
}

/// The text of `atlas.h`.
#[must_use]
pub fn c_header() -> String {
    let mut out = String::from(include_str!("header/start.h"));
    let _ = writeln!(
        out,
        "/* The major version of the interface: the engine refuses a module of another one. */\n\
         #define ATLAS_ABI_MAJOR {ABI_MAJOR}u\n\
         /* How many calls this header knows. It rises with each new one. */\n\
         #define ATLAS_API_LEVEL {API_LEVEL}u\n\
         /* The most entities of one batch. */\n\
         #define ATLAS_BATCH_ROWS {MAX_ROWS}u\n\
         /* Where each column begins in memory: a multiple of so many bytes. */\n\
         #define ATLAS_COLUMN_ALIGN {ALIGN}u\n\
         /* The entity of the one row of a script without components. */\n\
         #define ATLAS_NO_ENTITY ((int64_t){NO_ENTITY})\n",
    );
    out.push_str("/* What the functions of the interface answer. */\n");
    for (status, name, words) in Status::ALL {
        let _ = writeln!(out, "#define {name} ({}) /* {words} */", status as i32);
    }
    out.push_str("\n/* What a column holds, for AtlasLeaf. */\n");
    for (at, (name, of)) in LeafType::ALL.iter().enumerate() {
        let c = match of {
            LeafType::F64 => "double",
            LeafType::F32 => "float",
            LeafType::I32 => "int32_t",
            LeafType::U32 => "uint32_t",
            LeafType::I64 => "int64_t",
            LeafType::U64 => "uint64_t",
            LeafType::Bool => "uint8_t, 0 or 1",
        };
        let name = name.to_uppercase();
        let _ = writeln!(out, "#define ATLAS_LEAF_{name} {}u /* {c} */", at + 1);
    }
    out.push('\n');
    out.push_str(include_str!("header/types.h"));
    let _ = writeln!(
        out,
        "/* The name and the shape of each call, in the order of the functions below. */\n\
         static inline const char *const *atlas_call_names(void)\n{{\n    \
         static const char *const names[2 * ATLAS_API_LEVEL] = {{"
    );
    for call in CALLS {
        let _ = writeln!(out, "        \"{}\", \"{}\",", call.name, shape(call));
    }
    out.push_str("    };\n    return names;\n}\n\n");
    out.push_str(include_str!("header/calls.h"));
    let mut group = "";
    for (place, call) in CALLS.iter().enumerate() {
        let of = call.name.split('.').next().unwrap_or_default();
        if of != group {
            let _ = writeln!(out, "/* ---- {of} ---- */\n");
            group = of;
        }
        function(&mut out, place, call);
    }
    out.push_str(include_str!("header/end.h"));
    out
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use atlas_core::{err, AtlasError};
    use atlas_script::CALLS;

    use super::{c_header, c_name, Status};
    use crate::errors::{
        FRAME_ENDED, NEEDS_ONE_THREAD, NO_SUCH_CALL, OTHER_THREAD, REGISTRY, WRONG_VERSION,
    };

    #[test]
    fn every_call_has_a_c_name_of_its_own_and_a_comment() {
        let header = c_header();
        let mut names = BTreeSet::new();
        for call in CALLS {
            let name = c_name(call);
            assert!(names.insert(name.clone()), "{name} twice");
            assert!(name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'));
            assert!(
                header.contains(&format!("static inline int32_t {name}(")),
                "{name}"
            );
            assert!(header.contains(&format!(" * {}: ", call.name)), "{name}");
            // The names the function has besides those of the table, and words of C++.
            let taken = [
                "engine", "batch", "answer", "args", "out", "status", "class", "new",
            ];
            assert!(
                call.params.iter().all(|arg| !taken.contains(&arg.name)),
                "{name}"
            );
        }
        assert!(names.contains("atlas_input_pressed"));
        assert!(names.contains("atlas_math_abs_f64"));
        assert!(names.contains("atlas_log_info_category_text"));
        // A comment inside a comment would end it; the lines fit a screen.
        let words = CALLS.iter().flat_map(|c| [c.doc, c.unit]);
        assert!(words.into_iter().all(|w| !w.contains("*/")));
        assert!(header.lines().all(|line| line.len() < 130));
        assert!(!header.contains('\r') && header.is_ascii());
    }

    #[test]
    fn a_refusal_has_the_status_of_its_code() {
        let all: BTreeSet<i32> = Status::ALL.iter().map(|(s, ..)| *s as i32).collect();
        assert_eq!(all.len(), Status::ALL.len());
        let of = |error: &AtlasError| Status::of(error);
        assert_eq!(of(&err!(WRONG_VERSION)), Status::Version);
        assert_eq!(of(&err!(FRAME_ENDED)), Status::StaleHandle);
        assert_eq!(of(&err!(OTHER_THREAD)), Status::Thread);
        assert_eq!(of(&err!(NEEDS_ONE_THREAD)), Status::Thread);
        assert_eq!(of(&AtlasError::Internal(String::new())), Status::Internal);
        assert_eq!(of(&err!(NO_SUCH_CALL)), Status::NotFound);
        assert_eq!(REGISTRY.len(), 13);
    }
}
