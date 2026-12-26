//! What an error of a run says in the console: the text of the catalogues for its code, so a person
//! reads it in the language of the Studio, and the one thing to do, which is another for an
//! installed engine than for the people who build it. A code with no text of its own keeps the
//! words of its registry.

use atlas_core::AtlasError;

use crate::panel::{Diagnostic, Shared};

/// The context entry that names the catalogue text of an argument.
const SAY: &str = "say."; // fixed: a prefix no context of the engine uses

/// Says the argument `arg` of `error` with the catalogue text `key`, which may show the arguments
/// of the error and `more`.
#[must_use]
pub(super) fn say(error: &AtlasError, arg: &str, key: &str, more: &[(&str, &str)]) -> AtlasError {
    let mut d = error
        .to_diagnostic()
        .with_context(format!("{SAY}{arg}"), key);
    let more = more.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned()));
    d.args.extend(more);
    AtlasError::coded(d)
}

/// The console line of `error` in the language of the Studio. `installed`: this Studio belongs to
/// an install, whose person has a setup and no source.
#[must_use]
pub(crate) fn told(error: &AtlasError, shared: &Shared, installed: bool) -> Diagnostic {
    let mut line = Diagnostic::of(error, None);
    let d = error.to_diagnostic();
    let key = format!("error.{}.{:04}", d.code.category(), d.code.number());
    // Asked by the text that shows no argument: one that does is an error without them.
    let way_out = format!("{key}.fix");
    if !shared.has_text(&way_out) {
        return line;
    }
    let args = |of: &[(String, String)]| -> Vec<(String, String)> {
        let said = |name: &str| {
            let entry = format!("{SAY}{name}");
            let key = d.context.iter().find(|(k, _)| *k == entry)?;
            Some(shared.text(&key.1, &refs(&d.args)))
        };
        of.iter()
            .map(|(name, raw)| (name.clone(), said(name).unwrap_or_else(|| raw.clone())))
            .collect()
    };
    line.message = shared.text(&key, &refs(&args(&d.args)));
    let build = format!("{key}.build");
    let fix = if !installed && shared.has_text(&build) {
        build
    } else {
        way_out
    };
    line.fix = Some(shared.text(&fix, &[]));
    line
}

/// Whether this program belongs to an install.
#[must_use]
pub(crate) fn installed() -> bool {
    let exe = std::env::current_exe().ok();
    exe.is_some_and(|exe| atlas_install::install_root_of(&exe).is_some())
}

fn refs(args: &[(String, String)]) -> Vec<(&str, &str)> {
    args.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect()
}

#[cfg(test)]
#[path = "words_tests.rs"]
mod tests;
