//! The scripts of a project: listed in the settings (`scripts.files`) or found under `scripts/`.

use crate::testutil::Scratch;
use crate::{
    ats_files, behaviour_name, check_behaviour_names, lua_files, script_files, script_files_of,
    Manifest, SCRIPTS_DIR,
};

fn of(body: &str) -> atlas_core::Result<Option<Vec<String>>> {
    script_files_of("settings.atl", &format!("//! atlas settings 1\n{body}\n"))
}

fn refused(body: &str, key: &str, reason: &str) {
    let error = of(body).unwrap_err();
    assert_eq!(
        error.code().to_string(),
        "ATL-PROJECT-0026",
        "{body}: {error}"
    );
    let shown = error.to_string();
    assert!(shown.contains(&format!("`{key}`")), "{body}: {shown}");
    assert!(shown.contains("`settings.atl`"), "{body}: {shown}");
    assert!(shown.contains(reason), "{body}: {shown}");
}

#[test]
fn the_script_list_keeps_its_order() {
    assert_eq!(
        of(r#"{ scripts: { files: ["scripts/b.as", "a.as", "x/y.z.as"] } }"#).unwrap(),
        Some(vec![
            "scripts/b.as".to_owned(),
            "a.as".to_owned(),
            "x/y.z.as".to_owned()
        ])
    );
    assert_eq!(of(r"{ scripts: { files: [] } }").unwrap(), Some(vec![]));
    assert_eq!(of("{ }").unwrap(), None, "no list: the folder decides");
    assert_eq!(of(r"{ scripts: { } }").unwrap(), None);
    assert_eq!(of(r#"{ physics: { backend: "rapier" } }"#).unwrap(), None);
}

#[test]
fn a_bad_script_list_is_refused_naming_the_key() {
    refused(r#"{ scripts: ["a.as"] }"#, "scripts", "a struct");
    refused(
        r#"{ scripts: { files: "a.as" } }"#,
        "scripts.files",
        "a list",
    );
    refused(r"{ scripts: { files: [1] } }", "scripts.files", "a path");
    refused(
        r"{ scripts: { files: [], steps: 5 } }",
        "scripts.steps",
        "unknown",
    );
    for path in [
        "../a.as",
        "/a.as",
        "a.txt",
        "",
        ".as",
        "a//b.as",
        "./a.as",
        "a b.as",
        "a\\b.as",
        ".lua",
        "a.lua.bak",
        "a.luac",
        "../m.lua",
        "a.as.lua/",
    ] {
        let body = format!("{{ scripts: {{ files: [{path:?}] }} }}");
        refused(
            &body,
            "scripts.files",
            "is not a relative path to a .as, .ats or .lua file",
        );
    }
    refused(
        r#"{ scripts: { files: ["a.as", "b.as", "a.as"] } }"#,
        "scripts.files",
        "`a.as` is listed twice",
    );
    // The longest path is 256 bytes, as the manifest's.
    let longest = format!("{}.as", "a".repeat(253));
    let body = format!("{{ scripts: {{ files: [{longest:?}] }} }}");
    assert_eq!(of(&body).unwrap(), Some(vec![longest.clone()]));
    let body = format!("{{ scripts: {{ files: [\"a{longest}\"] }} }}");
    refused(&body, "scripts.files", "is not a relative path");
}

fn write(scratch: &Scratch, path: &str, text: &str) {
    let path = scratch.path().join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

#[test]
fn scripts_are_found_under_the_scripts_folder_in_path_order() {
    let scratch = Scratch::project("game");
    let manifest = Manifest::new("game").unwrap();
    assert!(script_files(scratch.path(), &manifest).unwrap().is_empty());
    assert_eq!(SCRIPTS_DIR, "scripts");
    write(&scratch, "scripts/z.as", "");
    write(&scratch, "scripts/sub/a.as", "");
    write(&scratch, "scripts/b.as", "");
    write(&scratch, "scripts/notes.txt", "");
    write(&scratch, "scripts/old.as.bak", "");
    write(&scratch, "other/x.as", "");
    assert_eq!(
        script_files(scratch.path(), &manifest).unwrap(),
        ["scripts/b.as", "scripts/sub/a.as", "scripts/z.as"]
    );
    // A list in the settings wins over the folder.
    write(
        &scratch,
        &manifest.settings,
        "//! atlas settings 1\n{ scripts: { files: [\"other/x.as\"] } }\n",
    );
    assert_eq!(
        script_files(scratch.path(), &manifest).unwrap(),
        ["other/x.as"]
    );
}

#[test]
fn lua_files_are_listed_and_found_beside_as_files() {
    assert_eq!(
        of(r#"{ scripts: { files: ["a.as", "scripts/m.lua", "b.as", "x.lua"] } }"#).unwrap(),
        Some(vec![
            "a.as".to_owned(),
            "scripts/m.lua".to_owned(),
            "b.as".to_owned(),
            "x.lua".to_owned()
        ])
    );
    let longest = format!("{}.lua", "a".repeat(252));
    let body = format!("{{ scripts: {{ files: [{longest:?}] }} }}");
    assert_eq!(of(&body).unwrap(), Some(vec![longest.clone()]));
    let body = format!("{{ scripts: {{ files: [\"a{longest}\"] }} }}");
    refused(&body, "scripts.files", "is not a relative path");
    let scratch = Scratch::project("game");
    let manifest = Manifest::new("game").unwrap();
    assert!(lua_files(scratch.path(), &manifest).unwrap().is_empty());
    write(&scratch, "scripts/z.lua", "");
    write(&scratch, "scripts/a.as", "");
    write(&scratch, "scripts/sub/b.lua", "");
    write(&scratch, "scripts/c.luac", "");
    write(&scratch, "scripts/d.lua.bak", "");
    assert_eq!(
        lua_files(scratch.path(), &manifest).unwrap(),
        ["scripts/sub/b.lua", "scripts/z.lua"]
    );
    assert_eq!(
        script_files(scratch.path(), &manifest).unwrap(),
        ["scripts/a.as"]
    );
    // A list in the settings wins over the folder, for both languages, in its order.
    write(
        &scratch,
        &manifest.settings,
        "//! atlas settings 1\n{ scripts: { files: [\"z.lua\", \"q.as\", \"a.lua\"] } }\n",
    );
    assert_eq!(
        lua_files(scratch.path(), &manifest).unwrap(),
        ["z.lua", "a.lua"]
    );
    assert_eq!(script_files(scratch.path(), &manifest).unwrap(), ["q.as"]);
}

#[test]
fn two_files_with_one_module_path_are_refused() {
    let temp = Scratch::new();
    let manifest = Manifest::new("game").unwrap();
    let write = |path: &str| {
        let file = temp.path().join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "").unwrap();
    };
    for path in [
        "scripts/mover.ats",
        "scripts/ai/mover.as",
        "scripts/mover.lua",
    ] {
        write(path);
    }
    assert_eq!(
        ats_files(temp.path(), &manifest).unwrap(),
        ["scripts/mover.ats"]
    );
    write("scripts/mover.as");
    for files in [ats_files, script_files] {
        let error = files(temp.path(), &manifest).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-PROJECT-0056");
        let shown = error.to_string();
        assert!(shown.contains("`scripts/mover.as`"), "{shown}");
        assert!(shown.contains("scripts/mover.ats"), "{shown}");
    }
    refused(
        r#"{ scripts: { files: ["a/b.ats", "a/b.as"] } }"#,
        "scripts.files",
        "one module",
    );
}

#[test]
fn a_behaviour_has_a_name_of_its_own() {
    // The behaviour that each file is, by the name of the file.
    let named = |files: &[&str], scripts: &[&str], components: &[&str]| {
        let behaviours: Vec<(&str, &str)> = files.iter().map(|f| (*f, behaviour_name(f))).collect();
        check_behaviour_names(&behaviours, scripts, components)
    };
    let refused = |behaviours: &[&str], scripts: &[&str], code: &str, says: &[&str]| {
        let error = named(behaviours, scripts, &["Look"]).unwrap_err();
        assert_eq!(error.code().to_string(), code, "{error}");
        let shown = error.to_string();
        for part in says {
            assert!(shown.contains(part), "{shown}");
        }
    };
    let all = ["scripts/Mover.as", "scripts/ai/Mover.lua", "scripts/a.as"];
    // Scripts that are systems may share a name: nothing names them on an entity.
    named(&[], &all, &["Mover"]).unwrap();
    named(&["scripts/a.as"], &all, &["Look"]).unwrap();
    assert_eq!(behaviour_name("scripts/ai/Mover.lua"), "Mover");
    assert_eq!(behaviour_name("Mover.as"), "Mover");
    let both = ["`scripts/Mover.as`", "`scripts/ai/Mover.lua`", "`Mover`"];
    refused(&all[..1], &all, "ATL-PROJECT-0057", &both);
    refused(&all[1..2], &all, "ATL-PROJECT-0057", &both);
    for taken in ["Look", "id", "name", "transform"] {
        let file = format!("scripts/{taken}.as");
        let says = [format!("`{file}`"), format!("`{taken}`")];
        refused(
            &[&file],
            &[&file],
            "ATL-PROJECT-0058",
            &[&says[0], &says[1]],
        );
    }
    for bad in ["my-mover", "2d", "a.b"] {
        let file = format!("scripts/{bad}.as");
        refused(&[&file], &[&file], "ATL-PROJECT-0059", &[&file, bad]);
    }
    named(&["_a1.as"], &["_a1.as"], &[]).unwrap();
    // The components of an `.ats` file have names of their own, and the file's is nobody's.
    let units = ["a/units.ats", "b/Mover.ats", "b/Lift.as"];
    let check = |all: &[(&str, &str)]| check_behaviour_names(all, &units, &["Look"]);
    check(&[("a/units.ats", "Mover"), ("a/units.ats", "Door")]).unwrap();
    let error = |all: &[(&str, &str)]| check(all).unwrap_err().to_string();
    let two = error(&[("a/units.ats", "Mover"), ("b/Mover.ats", "Mover")]);
    assert!(
        two.contains("`a/units.ats`") && two.contains("`b/Mover.ats`"),
        "{two}"
    );
    let two = error(&[("a/units.ats", "Lift")]);
    assert!(
        two.contains("`a/units.ats`") && two.contains("`b/Lift.as`"),
        "{two}"
    );
    assert!(error(&[("a/units.ats", "Look")]).contains("`a/units.ats`"));
}
