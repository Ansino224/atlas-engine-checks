//! The files a script names by a string literal (L-assets-16): the literals of each language, the
//! project files among them, and the cook that packs a file only a script names.

use atlas_assets::{reach, CookRules, Named, Project, ProjectPath};
use atlas_core::fuzz::mutations;
use atlas_format::Limits;

use crate::script_names::{script_strings, Literal};
use crate::testutil::Scratch;
use crate::{Manifest, ProjectRules, MANIFEST_FILE};

fn write(dir: &std::path::Path, relative: &str, text: &str) {
    let full = dir.join(relative);
    std::fs::create_dir_all(full.parent().unwrap()).unwrap();
    std::fs::write(full, text).unwrap();
}

fn lit(line: usize, text: &str) -> Literal {
    Literal {
        line,
        text: text.to_owned(),
    }
}

#[test]
fn the_literals_of_an_angelscript_file_skip_its_comments() {
    let text = "// \"in a line comment\"\n\
                void tick() { sound_play(\"sounds/a.wav\"); }\n\
                /* \"in a\n block\" */ string b = 'sounds/b.wav';\n\
                string c = \"\"\"sounds/c.wav\"\"\";\n\
                string d = \"say \\\"hi\\\"\"; string e = \"\";\n\
                string f = \"sounds/f.wav\";\n";
    assert_eq!(
        script_strings("scripts/a.as", text),
        [
            lit(2, "sounds/a.wav"),
            lit(4, "sounds/b.wav"),
            lit(5, "sounds/c.wav"),
            lit(6, ""),
            lit(7, "sounds/f.wav"),
        ],
        "an escaped literal is not a path, and the comments name nothing"
    );
}

#[test]
fn the_literals_of_a_lua_file_skip_its_comments() {
    let text = "-- \"in a line comment\"\n\
                sound_play(\"sounds/a.wav\")\n\
                --[[ \"in a\n long comment\" ]] local b = 'sounds/b.wav'\n\
                --[==[ ]] \"still a comment\" ]==]\n\
                local c = [[sounds/c.wav]] local d = [=[\nsounds/d.wav]=]\n\
                local e = t[ [[sounds/e.wav]] ] local f = t[1]\n\
                local g = \"sounds/\" .. name .. \".wav\"\n";
    assert_eq!(
        script_strings("scripts/a.lua", text),
        [
            lit(2, "sounds/a.wav"),
            lit(4, "sounds/b.wav"),
            lit(6, "sounds/c.wav"),
            lit(6, "sounds/d.wav"),
            lit(8, "sounds/e.wav"),
            lit(9, "sounds/"),
            lit(9, ".wav"),
        ],
        "a long string drops the line break that opens it"
    );
}

/// A long bracket of level 2, the Windows line break that opens a long string, and a line break
/// inside one that does not open it.
#[test]
fn a_lua_long_bracket_keeps_its_level_and_its_inner_line_breaks() {
    let text = "--[==[\n\"in a comment\"\n]==]\n\
                local h = [==[sounds/h.wav]==]\n\
                local i = [[\r\nsounds/i.wav]]\n\
                local j = [[s\nt]]\n";
    assert_eq!(
        script_strings("scripts/a.lua", text),
        [
            lit(4, "sounds/h.wav"),
            lit(5, "sounds/i.wav"),
            lit(7, "s\nt"),
        ]
    );
}

#[test]
fn an_unclosed_literal_or_comment_ends_the_scan_without_a_panic() {
    for (file, text) in [
        ("a.as", "string a = \"sounds/a.wav"),
        ("a.as", "/* \"sounds/a.wav\""),
        ("a.as", "string a = \"\"\"sounds/a.wav\""),
        ("a.lua", "local a = [==[sounds/a.wav]]"),
        ("a.lua", "--[[ \"sounds/a.wav\""),
        ("a.lua", "local a = 'sounds/a.wav\nlocal b = 1"),
    ] {
        assert!(script_strings(file, text).is_empty(), "{file}: {text}");
    }
    // Fuzz-lite: any change to a script is scanned without a panic.
    let seed = "-- c\nlocal a = [==[x]==] .. \"y\\\"\" --[[ z ]]\n/* w */ \"\"\"v\"\"\" 'u'";
    for mutated in mutations(seed.as_bytes(), 400) {
        let text = String::from_utf8_lossy(&mutated);
        let _ = script_strings("a.lua", &text);
        let _ = script_strings("a.as", &text);
    }
}

/// A project of `sounds/door.wav`, `models/hero.gltf`, `tests/data.txt` and `scripts/<file>`
/// holding `script`.
fn project_with(file: &str, script: &str) -> (Scratch, Project) {
    let dir = Scratch::new();
    let manifest = Manifest::new("demo").unwrap();
    write(dir.path(), MANIFEST_FILE, &manifest.to_text().unwrap());
    write(
        dir.path(),
        "scenes/main.atl",
        "//! atlas scene 1\n{ entities: [] }\n",
    );
    for (path, text) in [
        ("sounds/door.wav", "door"),
        ("sounds/bell.wav", "bell"),
        ("models/hero.gltf", "hero"),
        ("tests/data.txt", "data"),
    ] {
        write(dir.path(), path, text);
    }
    write(dir.path(), &format!("scripts/{file}"), script);
    let project = Project::open(dir.path()).unwrap();
    (dir, project)
}

fn source_names(project: &Project, file: &str) -> Vec<(String, String)> {
    ProjectRules
        .source_files(project, &ProjectPath::new(file).unwrap())
        .unwrap()
        .into_iter()
        .map(|Named { place, target }| (place, target))
        .collect()
}

fn pair(place: &str, target: &str) -> (String, String) {
    (place.to_owned(), target.to_owned())
}

#[test]
fn a_script_names_each_content_file_a_literal_is() {
    let script = "void tick() {\n\
                  sound_play(\"sounds/door.wav\");\n\
                  sound_play(\"sounds/door.wav\");\n\
                  string a = \"jump\"; string b = \"tests/data.txt\";\n\
                  string c = \"sounds/none.wav\"; string d = \"../x.wav\";\n\
                  string e = \"models/hero.gltf\"; string f = \"scripts/a.as\";\n\
                  }\n";
    let (_dir, project) = project_with("a.as", script);
    assert_eq!(
        source_names(&project, "scripts/a.as"),
        [
            pair("line 2", "sounds/door.wav"),
            pair("line 6", "models/hero.gltf"),
        ],
        "each file once, never itself, a test or a missing file"
    );
    let lua = "access = {}\nfunction tick(e)\n  sound_play('sounds/door.wav')\n  sound_play(\"sounds/\" .. \"bell.wav\")\nend\n";
    let (dir, project) = project_with("b.lua", lua);
    assert_eq!(
        source_names(&project, "scripts/b.lua"),
        [pair("line 3", "sounds/door.wav")],
        "a name built at run time is not seen"
    );
    // Any other source names nothing, even one whose text holds a path in quotes.
    assert!(source_names(&project, "sounds/door.wav").is_empty());
    for other in ["notes.txt", "scripts/notes.asx", "scripts/as"] {
        write(dir.path(), other, "\"sounds/door.wav\"");
        assert!(source_names(&project, other).is_empty(), "{other}");
    }
}

#[test]
fn the_cook_packs_a_file_only_a_script_names() {
    let (dir, project) = project_with("a.as", "void tick() { sound_play(\"sounds/door.wav\"); }\n");
    let reached = reach(
        &project,
        &[MANIFEST_FILE],
        &[&ProjectRules],
        &Limits::default(),
    )
    .unwrap();
    assert!(reached.problems.is_empty(), "{:?}", reached.problems);
    let door = ProjectPath::new("sounds/door.wav").unwrap();
    assert!(reached.files.contains_key(&door), "{:?}", reached.files);
    let unused: Vec<&str> = reached.unused.iter().map(ProjectPath::as_str).collect();
    assert_eq!(unused, ["models/hero.gltf", "sounds/bell.wav"]);
    drop(dir);
}

#[test]
fn an_ats_file_names_what_its_plain_texts_say() {
    let text = "#! atlas script 1\n# \"a.wav\"\nplay(\"b.wav\") # it's \"c.wav\"\n\
                log(\"{n}.wav\")\nlog(\"e\\n\")\nlog(\"open\nplay(\"f.wav\")\n";
    assert_eq!(
        script_strings("scripts/a.ATS", text),
        [lit(3, "b.wav"), lit(7, "f.wav")],
        "no comment, no text with a value and no text left open is a path"
    );
    let (_dir, project) = project_with(
        "a.ats",
        "#! atlas script 1\nsystem a():\n    play(\"sounds/door.wav\")\n",
    );
    let reached = reach(
        &project,
        &[MANIFEST_FILE],
        &[&ProjectRules],
        &Limits::default(),
    )
    .unwrap();
    assert!(reached.problems.is_empty(), "{:?}", reached.problems);
    for packed in ["scripts/a.ats", "sounds/door.wav"] {
        let path = ProjectPath::new(packed).unwrap();
        assert!(
            reached.files.contains_key(&path),
            "{packed}: {:?}",
            reached.files
        );
    }
}
