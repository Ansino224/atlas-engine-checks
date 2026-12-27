//! What the scripts of a project folder are to an editor (IN-2, inspector-scripts section 5): the
//! behaviours of every language as components with the fields they export, read by the loads a run
//! does and with the rule a run takes a stored value by. No entity is made and no `tick` runs.
//!
//! A run refuses the project at the first script that does not load. An editor goes on: such a
//! script is in the list with its error.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use atlas_core::Result;
use atlas_project::{behaviour_name, check_behaviour_name, Manifest, ScriptComponent};
use atlas_reflect::{Describe, Reflect, TypeRegistry};
use atlas_script::{Bindings, Budgets, Exports, Language};

use crate::content::{read_text, FolderSource};
use crate::script_components::component_names;
use crate::script_sinks::{run_types, EXTENSIONS};

/// The languages of this build.
fn languages() -> Vec<&'static Language> {
    vec![
        #[cfg(feature = "scripts")]
        &atlas_script_as::LANGUAGE,
        #[cfg(feature = "ats")]
        &atlas_script_ats::LANGUAGE,
        #[cfg(feature = "lua")]
        &atlas_script_lua::LANGUAGE,
    ]
}

/// The engine's components that a run gives its scripts.
struct Bound {
    types: TypeRegistry,
    /// What is drawn is read from the scene, and no script binds it.
    drawn: Vec<&'static str>,
    result: Result<()>,
}

impl atlas_scene::ComponentSink for Bound {
    fn component<T: Describe + Default + Reflect>(&mut self) {
        if self.result.is_ok() && !self.drawn.contains(&T::type_info().name) {
            self.result = self.types.register_component::<T>();
        }
    }
}

/// The components of a run of the engine alone.
fn engine_types() -> Result<Arc<TypeRegistry>> {
    let mut drawn = atlas_scene::ComponentNames::default();
    atlas_scene::drawn_components(&mut drawn);
    let mut bound = Bound {
        types: TypeRegistry::new(),
        drawn: drawn.0,
        result: Ok(()),
    };
    atlas_scene::engine_components(&mut bound);
    bound.result?;
    run_types(bound.types)
}

/// The component that a script of these `exports` is.
fn component(file: &str, exports: &Arc<Exports>) -> ScriptComponent {
    let fields = exports.fields().cloned().collect();
    let rule = Arc::clone(exports);
    ScriptComponent::new(file, fields, Arc::new(move |stored| rule.refused(stored)))
}

/// The behaviour scripts of the project in the folder `dir`, of every language of this build, by
/// the name of their component; a script that does not load is there with its error, by the name
/// of its file. A script that is a system is no component and is left out.
///
/// # Errors
/// The list of the scripts cannot be read: `ATL-PROJECT-0005`, a broken manifest or settings, two
/// files that are one module.
pub fn script_info(dir: &Path) -> Result<BTreeMap<String, ScriptComponent>> {
    let source = FolderSource::new(dir);
    let manifest = atlas_project::MANIFEST_FILE;
    let manifest = Manifest::parse(manifest, &read_text(&source, manifest)?)?;
    let languages = languages();
    let extensions: Vec<&str> = languages.iter().map(|l| l.extension).collect();
    let files = crate::content::script_files(&source, &manifest, &extensions)?;
    let mut out = BTreeMap::new();
    if files.is_empty() {
        return Ok(out);
    }
    let all = crate::content::script_files(&source, &manifest, &EXTENSIONS)?;
    let all: Vec<&str> = all.iter().map(String::as_str).collect();
    let types = engine_types()?;
    let names = component_names(&types);
    let bindings = Bindings::from_registry(&types);
    let load = |file: &str| -> Result<Vec<Arc<Exports>>> {
        let ending = file.rsplit_once('.').map(|(_, ending)| ending);
        let Some(language) = languages.iter().find(|l| ending == Some(l.extension)) else {
            return Ok(Vec::new());
        };
        let text = read_text(&source, file)?;
        let script = (language.load)(file, &text, &bindings, &Budgets::default())?;
        Ok(script.behaviours().into_iter().map(Arc::clone).collect())
    };
    let mut loaded = Vec::new();
    for file in &files {
        match load(file) {
            Ok(found) => loaded.extend(found.into_iter().map(|exports| (file, exports))),
            Err(error) => {
                for name in names_of(&source, file) {
                    let failed = ScriptComponent::failed(file, error.to_diagnostic());
                    out.entry(name).or_insert(failed);
                }
            }
        }
    }
    let declared: Vec<(&str, &str)> = loaded
        .iter()
        .map(|(file, exports)| (file.as_str(), exports.component()))
        .collect();
    for ((file, exports), one) in loaded.iter().zip(&declared) {
        let script = match check_behaviour_name(*one, &declared, &all, &names) {
            Ok(()) => component(file, exports),
            Err(error) => ScriptComponent::failed(file, error.to_diagnostic()),
        };
        // Two files of one name: the first says so.
        out.entry(exports.component().to_owned()).or_insert(script);
    }
    Ok(out)
}

/// What the components of a script that does not load are called: an `.ats` file still says so,
/// and any other one, or one that says nothing, has the name of its file.
fn names_of(source: &FolderSource, file: &str) -> Vec<String> {
    #[cfg(feature = "ats")]
    if file
        .rsplit_once('.')
        .is_some_and(|(_, ending)| ending == "ats")
    {
        let names =
            read_text(source, file).map(|text| atlas_script_ats::component_names(file, &text));
        if let Ok(names) = names {
            if !names.is_empty() {
                return names;
            }
        }
    }
    #[cfg(not(feature = "ats"))]
    let _ = source;
    vec![behaviour_name(file).to_owned()]
}
