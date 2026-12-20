//! Error registry for the `CLI` domain.

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    USAGE = "CLI", 1, Usage, Error, "Usage: {reason}", "Run `atlas help` for the list of commands and options.";
    CHECK_FAILED = "CLI", 2, Content, Error, "{failed} of {total} documents have errors", "Fix the documents listed above; every line starts with the code of its problem, and `atlas explain <code>` says what it means.";
    BAD_TABLE = "CLI", 3, Content, Warning, "The action table is damaged and was ignored: {reason}", "Nothing is lost: the cache is rebuilt by the next run. Delete the `.atlas/cache` folder if the warning does not go away.";
    UNKNOWN_TEMPLATE = "CLI", 4, Usage, Error, "`{template}` is not a project template; the templates are: {known}", "Pass one of the listed templates: data for a project of documents, native for a project with its own crate.";
    FEEDBACK_KEPT_LOCAL = "CLI", 5, Environment, Warning, "The feedback notes stay in the project: {reason}", "Install the GitHub CLI (gh) and run `gh auth login` with an account that can write to the repository, then run `atlas feedback push` again; or set feedback.upload to false in the project settings.";
    EXPLAIN_UNKNOWN = "CLI", 6, Usage, Error, "`{code}` is not the code of any error", "Copy the code from the diagnostic line, in the form ATL-DOMAIN-NNNN (for example ATL-CLI-0001); docs/reference/error-codes.md lists every code.";
    EXPLAIN_TOOL = "CLI", 7, Environment, Error, "The explanation program `{path}` could not run: {reason}", "Build it beside atlas with `cargo build -p atlas-cli -p atlas-explain`, or install the engine again; `atlas-explain <code>` prints the same page.";
    STAMP_FAILED = "CLI", 8, Environment, Error, "The engine executable `{path}` cannot be stamped: {reason}", "Check that the file is a Windows x64 executable of the engine and that its folder is writable, then run the command again; the file was left as it was.";
    NO_ENGINE_SOURCE = "CLI", 9, Environment, Error, "A native project is built with the source of Atlas Engine, which this engine does not have: give its folder with `--engine <dir>`", "Give the folder of the source with `atlas new <folder> --template native --engine <dir>`, or make a data project, whose behaviour is written in scripts and needs no source or compiler.";
    RUN_START = "RUN", 1, Environment, Error, "The run host could not start: {reason}", "Build the Studio and its `atlas` runner together (`cargo studio`), or run `atlas run <project>` in a terminal to see why it fails.";
    RUN_EXIT = "RUN", 2, Content, Error, "The run ended with exit code {code}: {last}", "Read the run output above in the console; `atlas run <project> --frames 1` repeats the start outside the Studio.";
    RUN_TIMEOUT = "RUN", 3, Environment, Warning, "The run did not stop within {ms} ms and was killed", "Nothing in the project changed. A run that ignores the stop request is ended after the grace period; check the project for a loop that never yields.";
    RUN_SCENE = "RUN", 4, Content, Error, "The project at `{project}` cannot run: {reason}", "Run `atlas check` on the project and fix what it reports; the runner reads the manifest, the entry scene, its entities, transforms and parent relations.";
    RUN_PROTOCOL = "RUN", 5, Environment, Error, "The runner `{exe}` cannot run projects for this Studio: {reason}", "Build the Studio and its runner together with `cargo studio` (it builds `atlas` and `atlas-studio` in one step); `atlas --version` prints the run protocol a runner speaks.";
    NO_CARGO = "RUN", 6, Environment, Error, "The project has its own crate, but `{cargo}` could not be started ({reason}): type `{command}` in `{folder}` once Rust is installed", "Install the Rust toolchain from rustup.rs (the engine ships no compiler), then run `atlas run` again; or remove Cargo.toml to run the project as data.";
    NO_WINDOW = "RUN", 7, Usage, Error, "This `atlas` was built without the feature `window`, so `atlas run --window` cannot open a window", "Build `atlas` with its default features (`cargo studio` does), or run the project without `--window`.";
    VIEW_REFUSED = "RUN", 8, Environment, Error, "The Game view at `{address}` did not take this run: {reason}", "Start the run with Play in the Studio, which opens the view and passes its address and token together; a run cannot show itself in a view it was not given, and nothing was sent.";
    TARGET_NOT_BUILT = "EXPORT", 1, Usage, Error, "This engine cannot export for `{target}` yet: it builds {known}", "Choose a preset whose target is one this message lists, or set the target of the preset in export.atl to one of them.";
    NO_RUNNER = "EXPORT", 2, Environment, Error, "The prebuilt runner `{path}` cannot be read: {reason}", "Install the engine again, or build the runner with `cargo run -p atlas-cli --example release_runner` in the engine source; `atlas export` copies it beside the game's pack.";
    NO_OUT = "EXPORT", 3, Usage, Error, "The export of preset `{preset}` has no output folder", "Give the folder with `--out <dir>`, or set out in the preset in export.atl.";
    OUT_NOT_EMPTY = "EXPORT", 4, Usage, Error, "The output folder holds `{file}`, which this export does not write; nothing was written", "Export into an empty folder or into the folder of an earlier export of this project, or move the file away; an export never deletes files it did not write.";
    NEEDS_COMPILER = "EXPORT", 5, Environment, Error, "The project has its own crate, so its export needs a Rust compiler: `{cargo}` could not be started ({reason}); type `{command}` in `{folder}` once Rust is installed", "Install the Rust toolchain from rustup.rs (the engine ships no compiler), then run `atlas export` again; a project without Cargo.toml exports with the prebuilt runner and needs none.";
    NATIVE_BUILD_FAILED = "EXPORT", 6, Content, Error, "The project's crate did not build (`{command}` ended with exit code {code}); nothing was written", "Run the command in the project folder to see cargo's errors, fix them, then export again.";
    BUILD_FAILED = "EXPORT", 7, Content, Error, "The project has {count} problems, so nothing was exported; the first: {first}", "Run `atlas check` on the project and fix what it reports, then export again.";
    WRITE_FAILED = "EXPORT", 8, Environment, Error, "The export could not write `{path}`: {reason}", "Check that the output folder is writable and has free space, then export again; files written before the failure are the ones of this export.";
    NO_CACHE_FOLDER = "EXPORT", 9, Environment, Error, "There is no folder for the build cache: {reason}", "Set LOCALAPPDATA on Windows (or XDG_CACHE_HOME or HOME elsewhere) to the user's folder; the build of an export never goes into the project.";
    NOT_SHOWN = "EXPORT", 10, Content, Warning, "The exported game does not show the {what} `{path}` (named at {place}): {reason}", "`atlas run` does not play it either, and gives the same reason. Until it is corrected the model stays in its rest pose; `atlas export --strict` refuses such an export.";
    STRICT_NOT_SHOWN = "EXPORT", 11, Content, Error, "The exported game would not show {count} of its files, so nothing was exported; the first: {first}", "Export without --strict to get the game and the list of what it does not show, or correct or remove those animations in the scenes of the export.";
    VERIFY_FAILED = "EXPORT", 12, Content, Error, "The exported game does not run as its project does: {reason}", "Export again; if it fails again, run the executable with `--headless --frames 60 --result` and `atlas run` on the project and compare their last lines. The files of the export were left in their folder.";
    NOT_EDITABLE = "EXPORT", 13, Environment, Error, "The executable cannot be given the identity of the game: {reason}", "Install the engine again, or build the runner again with `cargo run -p atlas-cli --example release_runner` in the engine source; a project with its own crate must build a Windows executable of the target with the Microsoft linker. Nothing was written.";
    BAD_ICON = "EXPORT", 14, Content, Error, "The icon `{path}` cannot be used: {reason}", "Set `identity.icon` of the preset in export.atl to a square PNG or JPEG picture of the project of 256 to 1024 pixels, or remove the field to take the engine's icon. Nothing was written.";
    SIGN_NO_COMMAND = "EXPORT", 15, Environment, Error, "The preset `{preset}` signs the executable, but the environment variable {variable} is not set; nothing was written", "Set ATLAS_SIGN_COMMAND to the signing program and its arguments, with {file} where the path of the executable goes (for example signtool sign /fd SHA256 /a {file}), or set sign to false in the preset. The project never holds the command, a key or a password.";
    SIGN_FAILED = "EXPORT", 16, Environment, Error, "Signing `{file}` failed: {reason}; nothing was written", "Run the command of ATLAS_SIGN_COMMAND by hand on a copy of the executable to see why it fails; it runs without a shell, so quote a path with spaces and give the program's full path. Export again once it signs.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        atlas_core::validate_registry(super::REGISTRY).unwrap();
    }
}
