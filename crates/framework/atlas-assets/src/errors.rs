//! Error registry for the `ASSET` domain and the `PACK` domain (the `atlaspack` format).

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    DUPLICATE_ID = "ASSET", 1, Content, Error, "The asset id `{id}` is declared by two documents: `{first}` and `{second}`", "Give one of the two documents another id; an id names one asset in the whole project (a copied document needs a new id).";
    UNKNOWN_ID = "ASSET", 2, Usage, Error, "No document of the project declares the id `{id}`", "Check the spelling of the id, or scan the project again if the document was added after the index was built.";
    PATH_NOT_ALLOWED = "ASSET", 3, Content, Error, "The project path `{path}` is not allowed: {reason}", "Use a relative path with `/` that names a file inside the project, without `..`, drive letters, device names or the `.atlas` folder.";
    LINK_ESCAPES = "ASSET", 4, Content, Error, "`{path}` leads outside the project through a link", "Replace the link with a copy of the file, or move its target inside the project.";
    IO = "ASSET", 5, Environment, Error, "Cannot read `{path}`: {reason}", "Check that the file exists, is a regular file with UTF-8 text, and that you may read it.";
    TOO_MANY_FILES = "ASSET", 6, Content, Error, "The project has more than {limit} files or is nested deeper than the scan allows ({what})", "Split the project, or raise the scan limit if the folder is trusted.";
    FILE_TOO_LARGE = "ASSET", 7, Content, Error, "`{path}` has more than {limit} bytes", "Split the document, or raise the file limit if the project is trusted.";
    UNRESOLVED_ASSET_REF = "ASSET", 8, Content, Error, "`{file}` refers to the id `{id}` at `{path}`, and neither the document nor any document of the project declares it", "Check the spelling of the id, register the asset (a document with that id), or remove the reference.";
    MISSING_FILE_REF = "ASSET", 9, Content, Error, "`{file}` refers to the file `{target}` at `{path}`, which is not in the project", "Add the file, fix the path (it is relative to the project folder), or remove the reference.";
    RELOAD_KEPT_OLD = "ASSET", 10, Content, Error, "Reloading `{place}` failed, so the previous version stays in use: {reason}", "Fix the file and save it again; it is reloaded when it changes.";
    RELOAD_DIFFERS = "ASSET", 11, Content, Warning, "The recording reloaded `{file}` at tick {tick} with content {recorded}, and the file now holds {actual}: the replay goes on with the file as it is", "Put the file back as it was when the run was recorded (from version control or a project version) and replay again.";
    NOT_A_PACK = "PACK", 1, Content, Error, "`{file}` is not an Atlas pack: {reason}", "Give the game executable the `.atlaspack` file that the export wrote beside it.";
    PACK_DAMAGED = "PACK", 2, Content, Error, "`{file}` is damaged: {reason}", "Export the project again; a pack that was cut short or changed after the export cannot be read.";
    PACK_HASH_MISMATCH = "PACK", 3, Content, Error, "The entry `{path}` of `{file}` does not match its hash", "Export the project again; the pack was changed after it was written.";
    PACK_MANIFEST_INVALID = "PACK", 4, Content, Error, "The manifest of `{file}` is not valid: {reason}", "Check the project's entry scene, tick rate and engine features, then export again.";
    PACK_MISSING_FEATURE = "PACK", 5, Content, Error, "`{file}` needs the engine feature `{feature}`, which this runtime build does not have", "Export with the native build method, or use a runtime built with that feature.";
    PACK_DUPLICATE_ENTRY = "PACK", 6, Usage, Error, "The pack already has an entry `{path}`", "Add each path once; `manifest.atl` is written by the pack itself.";
    COOK_UNRESOLVED = "PACK", 7, Content, Error, "The project cannot be cooked: {count} reference(s) do not resolve; the first: {first}", "Fix every reference `atlas check` reports (a missing file, an unknown id, a source that does not import), then cook again; nothing was written.";
    NOT_BUILT = "PACK", 8, Usage, Error, "`{path}` has no product in the build cache", "Run `atlas build` on the project before cooking it, so every reached document has its built form.";
    BUILD_MANIFEST_INVALID = "PACK", 9, Content, Error, "The build manifest is not valid: {reason}", "Run `atlas build` again; it writes the manifest and its products anew.";
    PACK_RUN_MISMATCH = "PACK", 10, Content, Error, "`{file}` asks for the {what} {asked}, and this runtime runs at {actual}", "Export the project again with this engine; a project run is seed 1 at 60 ticks a second until projects choose their own.";
    NO_USER_FOLDER = "PACK", 11, Environment, Error, "The user's data folder cannot be found: {reason}", "Set the variable the message names to an absolute folder the user may write (APPDATA on Windows, XDG_DATA_HOME or HOME elsewhere); the game keeps its saves, settings and reports there.";
    PACK_NOT_IMPORTED = "PACK", 12, Content, Error, "The pack has no imported product of `{path}`", "Export the project again with this engine: a pack of version 3 holds the models and the pictures of meshes its scenes name, and the skeletons and clips its animators and their graphs play. A model that only code names is packed with its skeleton and every clip when `pack.include` of the settings matches it or a script names it by a literal.";
    PRODUCT_DAMAGED = "PACK", 13, Content, Error, "The product `{path}` of the pack is damaged: {reason}", "Export the project again with this engine; a product is read whole or not at all.";
    NOT_PACKED = "PACK", 14, Content, Error, "The pack has no `{path}`: a file code names by a name built at run time is packed when `pack.include` of the settings matches it", "Add a glob that matches the file to `pack.include` in settings.atl (for example pack: { include: [\"sounds/voices/*.wav\"] }), or name the file as a literal in the script, then export again.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        atlas_core::validate_registry(super::REGISTRY).unwrap();
    }
}
