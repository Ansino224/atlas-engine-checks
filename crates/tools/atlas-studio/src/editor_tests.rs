//! The command a place opens with: the person's own, an editor of `PATH`, quoted parts and marks.

use super::{command_for, fill, find, setting, split, start, Place, ENDINGS};

struct Folder(std::path::PathBuf);

impl Folder {
    fn new(test: &str) -> Self {
        let name = format!("atlas-editor-{test}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn place(column: Option<u32>) -> Place {
    Place {
        path: "my project/a.wgsl".into(),
        line: 7,
        column,
    }
}

#[test]
fn the_persons_command_is_split_and_filled_in() {
    assert_eq!(split("  code  -g x "), ["code", "-g", "x"]);
    let words = split("\"C:/Some Editor/e.exe\" \"\" --at={line} \"{file}\"");
    assert_eq!(words, ["C:/Some Editor/e.exe", "", "--at={line}", "{file}"]);
    let filled = fill("{file}:{line}:{column}", &place(Some(12)));
    assert_eq!(filled, "my project/a.wgsl:7:12");
    assert_eq!(fill("{line}:{column}", &place(None)), "7:1");
    // A command that does not say where the file goes gets it last.
    let command = command_for(Some("vim +{line}"), &[]).unwrap();
    assert_eq!(command, ["vim", "+{line}", "{file}"]);
}

#[test]
fn an_editor_on_the_path_is_found_whole_and_the_persons_goes_first() {
    let dir = Folder::new("path");
    let file = dir.0.join(format!("zed{}", ENDINGS[0]));
    std::fs::write(&file, b"").unwrap();
    let folders = [std::path::PathBuf::from("relative"), dir.0.clone()];
    let command = command_for(None, &folders).unwrap();
    assert_eq!(command[0], file.to_string_lossy());
    assert_eq!(command[1..], ["{file}:{line}:{column}"]);
    assert_eq!(
        command_for(Some("zed {file}"), &folders).unwrap()[0],
        file.to_string_lossy()
    );
    assert_eq!(
        command_for(Some("other {file}"), &folders).unwrap()[0],
        "other"
    );
    assert!(find("sub/zed", &folders).is_none());
    assert!(find("code", &folders).is_none());
}

#[test]
fn the_setting_is_a_field_of_the_preferences() {
    let dir = Folder::new("prefs");
    let file = dir.0.join("prefs.atl");
    assert_eq!(setting(&file), None);
    std::fs::write(&file, "//! atlas prefs 1\n{ editor: \"edit {file}\" }\n").unwrap();
    assert_eq!(setting(&file).as_deref(), Some("edit {file}"));
    std::fs::write(&file, "//! atlas prefs 1\n{ editor: \" \" }\n").unwrap();
    assert_eq!(setting(&file), None);
}

#[test]
fn a_program_that_does_not_start_is_atl_studio_0020() {
    let dir = Folder::new("start");
    let program = dir.0.join("none").to_string_lossy().into_owned();
    let error = start(&[program, "{file}".to_owned()], &place(None)).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-STUDIO-0020");
    assert!(!start(&[], &place(None)).unwrap());
}
