//! The files a material needs in an export (SH-4): [`MaterialRules`] is the [`CookRules`] of the
//! two documents of a material and of the project's shader modules.
//!
//! | File | Names |
//! |---|---|
//! | `material` | its type (`type`, unless it is the engine's `standard`) and its pictures (`textures.<id>`) |
//! | `material_type` | the module of its surface (`template`) |
//! | a shader (`.wgsl`) | the modules of the project it imports (`import project::noise`) |

use atlas_core::Result;
use atlas_format::Document;
use atlas_reflect::Value;
use atlas_shader::{imports_of, project_module_file, VARIANTS_FILE};

use crate::cook::{CookRules, Named};
use crate::{Project, ProjectPath, MATERIAL_TYPE, MATERIAL_TYPE_TYPE, STANDARD};

/// The extension of a shader of a project.
const SHADER: &str = "wgsl"; // fixed: the file project_module_file names

/// The cook rules of materials (see the module documentation).
#[derive(Clone, Copy, Debug, Default)]
pub struct MaterialRules;

fn named(place: impl Into<String>, target: impl Into<String>) -> Named {
    Named {
        place: place.into(),
        target: target.into(),
    }
}

/// The text field `name` of `value`, when it says something.
fn text<'a>(value: &'a Value, name: &str) -> Option<&'a str> {
    match value.field(name) {
        Some(Value::Str(text)) if !text.is_empty() => Some(text),
        _ => None,
    }
}

impl CookRules for MaterialRules {
    fn document_files(
        &self,
        _project: &Project,
        _path: &ProjectPath,
        document: &Document,
    ) -> Result<Vec<Named>> {
        let value = &document.value;
        let doc_type = document.header.doc_type.as_str();
        let mut out = Vec::new();
        if doc_type == MATERIAL_TYPE_TYPE {
            let file = text(value, "template").and_then(project_module_file);
            out.extend(file.map(|file| named("template", file)));
        } else if doc_type == MATERIAL_TYPE {
            let ty = text(value, "type").filter(|ty| *ty != STANDARD);
            out.extend(ty.map(|ty| named("type", ty)));
            if let Some(Value::Struct(slots)) = value.field("textures") {
                for (id, picture) in slots {
                    if let Value::Str(picture) = picture {
                        if !picture.is_empty() {
                            out.push(named(format!("textures.{id}"), picture.clone()));
                        }
                    }
                }
            }
        }
        Ok(out)
    }

    fn source_files(&self, project: &Project, path: &ProjectPath) -> Result<Vec<Named>> {
        if path.as_str().rsplit_once('.').map(|(_, end)| end) != Some(SHADER) {
            return Ok(Vec::new());
        }
        let imports = imports_of(&project.read(path)?);
        let of = |module: &String| {
            let place = format!("import {module}");
            Some(named(place, project_module_file(module)?))
        };
        Ok(imports.iter().filter_map(of).collect())
    }

    fn is_content(&self, path: &ProjectPath) -> bool {
        // The accepted shaders are for the check, not for a game.
        path.as_str() != VARIANTS_FILE
    }
}
