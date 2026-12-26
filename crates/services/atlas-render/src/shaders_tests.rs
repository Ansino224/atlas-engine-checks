use atlas_shader::{validate, Options};

use crate::shaders::{is_material_part, library, shader_modules, source, Program};

/// The text of a module after its `import` lines, as the composer keeps it.
fn without_imports(text: &str) -> String {
    text.split_inclusive('\n')
        .filter(|line| !line.trim_start().starts_with("import "))
        .collect()
}

#[test]
fn every_engine_shader_validates_without_a_gpu() {
    let library = library();
    for (name, file, _) in shader_modules() {
        if is_material_part(name) {
            continue;
        }
        let composed = library
            .compose(name, &Options::new())
            .unwrap_or_else(|e| panic!("{file}: {e}"));
        if let Err(e) = validate(&composed) {
            panic!("{file}: {}", e.to_diagnostic().message);
        }
    }
    // The two parts of the standard type, whole.
    crate::Surface::standard().unwrap();
}

#[test]
fn every_wgsl_file_of_the_crate_is_in_the_library() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files: Vec<String> = std::fs::read_dir(src)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| {
            std::path::Path::new(name)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("wgsl"))
        })
        .collect();
    files.sort();
    assert!(files.len() >= 8, "{files:?}");
    for file in files {
        let path = format!("atlas-render/src/{file}");
        assert!(
            shader_modules().iter().any(|(_, f, _)| *f == path),
            "{path} is not in shaders::MODULES"
        );
    }
}

#[test]
fn composed_lit_shader_equals_the_concat_text() {
    // Until SH-1 the casters, post and sky sources were `concat!(shader.wgsl, <own>.wgsl)`; the
    // composed text must be that same text, so every picture stays bit for bit.
    let common = include_str!("shader.wgsl");
    for (program, own) in [
        (Program::Casters, include_str!("casters.wgsl")),
        (Program::Post, include_str!("post.wgsl")),
        (Program::Sky, include_str!("sky.wgsl")),
        (Program::Occlusion, include_str!("ao.wgsl")),
    ] {
        assert!(
            own.lines().any(|l| l == "import atlas::lit_common;"),
            "{program:?} does not import the lit common module"
        );
        let expected = format!("{common}{}", without_imports(own));
        assert_eq!(source(program).unwrap(), expected, "{program:?}");
    }
}
