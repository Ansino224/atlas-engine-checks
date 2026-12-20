//! GPU errors in the Console (GI-15): those of the Studio's own device (the viewport, the project
//! pictures, the Game view's layer), one row each with its count, and those a run says in its
//! output, whose later lines count in the row of the first.

#[cfg(any(test, feature = "window"))]
use {
    crate::shared::Diagnostic,
    crate::shell::Studio,
    crate::viewport::render::Problems,
    atlas_rhi::GpuErrors,
};

/// The code of every error the graphics library reports.
const CODE: &str = "ATL-RHI-0005"; // fixed: the code atlas-rhi gives them

/// After a frame: the items the device refused and the GPU errors worth saying now go to the
/// Console. One atomic read when there is nothing, and the Studio is not touched, so it rests.
#[cfg(any(test, feature = "window"))]
pub(crate) fn report(app: &mut Studio, problems: &mut Problems, errors: &GpuErrors) {
    let errors = errors.due();
    if problems.is_empty() && errors.is_empty() {
        return;
    }
    let shared = app.shared_mut();
    shared.changed = true;
    for (entity, error) in problems.drain(..) {
        shared.report(Diagnostic::of(&error, Some(&entity)));
    }
    for error in errors {
        let count = u32::try_from(error.added).unwrap_or(u32::MAX);
        let one = atlas_rhi::GpuError { count: 1, ..error };
        let mut line = Diagnostic::of(&one.error(), None);
        if one.others {
            line.message = shared.text("console.gpu_others", &[]);
        }
        shared.report(Diagnostic { count, ..line });
    }
}

/// A line of a run's output without the count a GPU error ends with (`... (10 times)`), and that
/// count: the times it came in all.
pub(crate) fn counted(code: &str, line: String) -> (String, Option<u32>) {
    if code != CODE || !line.starts_with("atlas run: ") {
        return (line, None);
    }
    let split = line
        .strip_suffix(" times)")
        .and_then(|l| l.rsplit_once(" ("));
    match split.map(|(text, n)| (text.to_owned(), n.parse::<u32>())) {
        Some((text, Ok(count))) => (text, Some(count)),
        _ => (line, None),
    }
}
