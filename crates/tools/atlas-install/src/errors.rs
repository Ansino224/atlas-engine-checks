//! Error registry of `atlas-install`: the `INSTALL` domain of the beta installer
//! (`docs/design/distribution/beta-installer.md`).

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    BAD_INSTALL_FILE = "INSTALL", 1, Content, Error, "The install file {file} is not valid: {reason}", "The files .atlas-root, installed.atl and install-manifest.atl are written by the installer; one changed by hand or damaged is not repaired: reinstall Atlas over the same folder.";
    PATH_OUTSIDE_ROOT = "INSTALL", 2, Content, Error, "The path `{path}` in {file} leaves the install folder", "An install path is relative to the install folder: parts separated by `/`, none empty, `.` or `..`, and no drive, colon or backslash.";
    NO_SENTINEL = "INSTALL", 3, Usage, Error, "The folder `{folder}` holds no Atlas sentinel (.atlas-root) of this install", "Atlas removes a folder as a whole only when it carries the sentinel the installer wrote; remove a folder without one by hand after checking what it holds.";
    PROJECT_INSIDE = "INSTALL", 4, Usage, Error, "The folder `{folder}` holds an Atlas project ({project}); nothing in it is removed", "Projects are never touched by the installer: move the project out of the install folder, then run the uninstall again.";
    BAD_ROOT = "INSTALL", 5, Usage, Error, "The folder cannot be an install folder: {reason}", "Pick a folder of its own for Atlas, such as the default %LOCALAPPDATA%\\Atlas Engine.";
    UNKNOWN_GROUP = "INSTALL", 6, Usage, Error, "Unknown uninstall group `{name}`", "The groups are releases, release/<version>, hub, caches and settings, separated by commas.";
    INSTALL_IO = "INSTALL", 7, Environment, Error, "Could not {action} {path}: {detail}", "Check that the folder exists, that no other program holds the file and that the account may write there.";
    BAD_ZIP = "INSTALL", 8, Content, Error, "The payload {file} is not a zip Atlas reads: {reason}", "The payload is written by the release step as one plain zip; download it again, or take it from the release folder it came from.";
    ENTRY_REFUSED = "INSTALL", 9, Content, Error, "The entry `{name}` in {file} is refused: {reason}", "A payload holds each file once, under a plain name Windows accepts, stored or deflated and not encrypted, and only the files its release.atl lists.";
    FILE_CHANGED = "INSTALL", 10, Content, Error, "The file `{name}` in {file} is not the file its record names: {reason}", "The payload was changed or damaged after the release step wrote it; download it again. Nothing of it was installed.";
    ENTRY_TOO_LARGE = "INSTALL", 11, Content, Error, "The entry `{name}` in {file} is larger than the limit of {limit} bytes", "A payload whose entries pass the limits is refused before anything is written, as a decompression bomb would be; a real release stays far below them.";
    BAD_SHORTCUT = "INSTALL", 12, Usage, Error, "The shortcut to `{target}` cannot be written: {reason}", "A shortcut names a full path that starts with a drive letter, of at most 259 characters, and its app id is one word of at most 127 characters with no space.";
    UNREADABLE_SHORTCUT = "INSTALL", 13, Content, Error, "The shortcut {file} is not one Atlas reads: {reason}", "Atlas reads the shortcuts it writes and those the shell saves; one damaged or written by another program is reported and left as it is.";
    ADOPT_ASKED = "INSTALL", 14, Usage, Error, "The folders {folder} of the install folder were made before this install and hold no sentinel of it", "Atlas builds made before the installer write these folders; run the install again with --yes to adopt them (their content then goes with the uninstall of their group), or move them away first.";
    RELEASE_DIFFERS = "INSTALL", 15, Content, Error, "The release {version} is already installed with other files: {reason}", "An installed release is never changed in place: install another version, or uninstall this release first and install it again.";
    ATLAS_RUNNING = "INSTALL", 16, Usage, Error, "Atlas is running: {running}; nothing was changed", "Close every Atlas Hub and Studio window (save your work first), then run the command again; Atlas never ends a program.";
    NO_INSTALL = "INSTALL", 17, Usage, Error, "No Atlas is installed in {folder}", "Install a release with `atlas install --from <payload zip>`, or name its folder with --root; update sources belong to an install.";
    BAD_SOURCE = "INSTALL", 18, Usage, Error, "The update source is refused: {reason}", "A source is `folder <full path>` of a folder with a channel.atl, or `github <owner>/<repo>`; `atlas source list` shows the ones set with their numbers.";
    NOT_SIGNED_IN = "INSTALL", 19, Environment, Error, "not signed in to GitHub ({reason}); run `gh auth login`", "Atlas asks the GitHub command line (gh) you use for its sign-in at each check and keeps nothing: install it from cli.github.com, run `gh auth login`, and check again. A folder source needs no sign-in.";
    NO_SOURCE = "INSTALL", 20, Usage, Error, "No update source is set", "Add one with `atlas source add github <owner>/<repo>` or `atlas source add folder <path>`, then check again.";
    SOURCE_FAILED = "INSTALL", 21, Environment, Error, "The update source {source} gave no release: {reason}", "The next source is asked by itself; check the connection, the folder or the repository's name, or remove the source with `atlas source remove <n>`.";
    NO_PREVIOUS = "INSTALL", 22, Usage, Error, "There is no version to go back to: {reason}", "An update keeps the version before it, and going back uses it once; install an older release with `atlas install --from <payload zip>` to use that one.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        assert_eq!(atlas_core::validate_registry(super::REGISTRY), Ok(()));
    }
}
