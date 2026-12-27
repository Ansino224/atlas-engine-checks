//! `docs/reference/engine-calls.md`, written from the table of engine calls: what a script of any
//! language can ask of the engine.

use std::fmt::Write as _;

use atlas_script::{Call, CALLS};

use crate::calls::shape;
use crate::header::{c_name, meaning, threads, with_unit};
use crate::C_EXAMPLE;

/// `text` inside a cell of a table.
fn cell(text: &str) -> String {
    text.replace('|', "\\|")
}

/// What `call` answers, in words.
fn answer(call: &Call) -> String {
    let of = shape(call);
    let word = of.split('>').nth(1).unwrap_or_default();
    let what = match word {
        "" => return "nothing".to_owned(),
        "bool" => "yes or no",
        "text" => "a text",
        "u64" => "a handle",
        "f32" | "f64" => "a number",
        _ => "a whole number",
    };
    with_unit(what, call.unit)
}

/// The text of the page.
#[must_use]
pub fn calls_page() -> String {
    let mut out = String::from(
        "# Engine calls of a script\n\n\
         What a script can ask of the engine, in every language Atlas supports. Generated from \
         the one table of calls by `atlas-ci regen`: do not edit.\n\n\
         - **Call** is the name of the call. AngelScript and Lua also know it by the older name \
         below it.\n\
         - **Threads:** a call with `any` may be made by a script whose entities run on several \
         threads. One with `one` is refused there; in a script that runs its entities in batches \
         it ends the batch.\n\
         - **In C** is the function of `atlas.h` and the shape `find_call` takes.\n",
    );
    let _ = write!(
        out,
        "\n## A module in C\n\nThe whole of a script that moves entities. The functions of \
         `atlas.h` find the calls once and make them for the row that runs; the header says what \
         each one takes, answers and refuses.\n\n```c\n{C_EXAMPLE}```\n"
    );
    let mut group = "";
    for call in CALLS {
        let of = call.name.split('.').next().unwrap_or_default();
        if of != group {
            let _ = write!(
                out,
                "\n## {of}\n\n| Call | What it does | Takes | Answers | Threads | In C |\n\
                 |---|---|---|---|---|---|\n"
            );
            group = of;
        }
        let takes: Vec<String> = call
            .params
            .iter()
            .map(|arg| format!("`{}`: {}", arg.name, meaning(arg)))
            .collect();
        let takes = if takes.is_empty() {
            "nothing".to_owned()
        } else {
            takes.join("<br>")
        };
        let _ = writeln!(
            out,
            "| `{}`<br>`{}` | {} | {} | {} | {} | `{}`<br>`{}` |",
            call.name,
            call.flat,
            cell(call.doc),
            cell(&takes),
            answer(call),
            threads(call),
            c_name(call),
            shape(call),
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use atlas_script::CALLS;

    use super::calls_page;

    #[test]
    fn the_page_has_a_row_for_every_call_and_a_heading_for_every_group() {
        let page = calls_page();
        let rows = page.lines().filter(|line| line.starts_with("| `")).count();
        assert_eq!(rows, CALLS.len());
        let mut headings: Vec<&str> = page.lines().filter(|l| l.starts_with("## ")).collect();
        assert!(headings.contains(&"## input"));
        let all = headings.len();
        headings.sort_unstable();
        headings.dedup();
        assert_eq!(
            headings.len(),
            all,
            "the rows of a group are together in the table"
        );
        assert!(page.contains("| `input.pressed`<br>`action_pressed` |"));
        assert!(page.contains("`angle`: a number, in rad"));
    }
}
