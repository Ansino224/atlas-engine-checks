//! The component types the host knows, so `scene.entity.set` can refuse a value of the wrong
//! kind for a reflected field. A name the host does not know is accepted as it is.
//!
//! A behaviour script is a component too ([`ScriptComponent`], inspector-scripts section 5): the
//! host reads the project's scripts and gives the list with [`ComponentTypes::set_scripts`].

use std::collections::BTreeMap;
use std::sync::Arc;

use atlas_core::{err, AtlasError, Diagnostic};
use atlas_reflect::{Describe, FieldSchema, TypeInfo, Value};

use crate::errors::UNKNOWN_COMPONENT;

/// The values, by name, that no field of a script takes, each with why.
pub type Refuse = dyn Fn(&[(String, Value)]) -> Vec<(String, String)> + Send + Sync;

/// A behaviour script as a component: the fields it exports, whatever its language.
#[derive(Clone)]
pub struct ScriptComponent {
    file: String,
    fields: Vec<FieldSchema>,
    /// The rule of the run; `None` for a script that never loaded.
    refuse: Option<Arc<Refuse>>,
    error: Option<Diagnostic>,
}

impl std::fmt::Debug for ScriptComponent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScriptComponent")
            .field("file", &self.file)
            .field("fields", &self.fields)
            .field("error", &self.error)
            .finish_non_exhaustive()
    }
}

impl ScriptComponent {
    /// The script `file` with the `fields` it exports, in their order, and the rule that says
    /// which values they take.
    #[must_use]
    pub fn new(file: &str, fields: Vec<FieldSchema>, refuse: Arc<Refuse>) -> Self {
        Self {
            file: file.to_owned(),
            fields,
            refuse: Some(refuse),
            error: None,
        }
    }

    /// The script `file`, which does not load for `error`.
    #[must_use]
    pub fn failed(file: &str, error: Diagnostic) -> Self {
        Self {
            file: file.to_owned(),
            fields: Vec::new(),
            refuse: None,
            error: Some(error),
        }
    }

    /// The script's project path.
    #[must_use]
    pub fn file(&self) -> &str {
        &self.file
    }

    /// The exported fields in declaration order; of a script that no longer loads, the last ones.
    #[must_use]
    pub fn fields(&self) -> &[FieldSchema] {
        &self.fields
    }

    /// Why the script does not load.
    #[must_use]
    pub fn error(&self) -> Option<&Diagnostic> {
        self.error.as_ref()
    }

    /// The values of `stored` that no field takes, each with why (`ATL-PROJECT-0060` in a run).
    #[must_use]
    pub fn refused(&self, stored: &[(String, Value)]) -> Vec<(String, String)> {
        self.refuse.as_ref().map_or_else(Vec::new, |f| f(stored))
    }

    /// Whether it loaded once, so its fields are known.
    #[must_use]
    pub fn is_known(&self) -> bool {
        self.refuse.is_some()
    }
}

/// Reflected component types by name, and the project's behaviour scripts.
#[derive(Clone, Debug, Default)]
pub struct ComponentTypes {
    types: BTreeMap<String, TypeInfo>,
    scripts: BTreeMap<String, ScriptComponent>,
}

impl ComponentTypes {
    /// Makes the reflected type `T` known under its own name.
    pub fn register<T: Describe>(&mut self) -> &mut Self {
        let info = T::type_info();
        self.types.insert(info.name.to_owned(), info);
        self
    }

    /// The names of the registered types, in name order.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.types.keys().map(String::as_str)
    }

    /// The description of the type named `name`, if registered.
    #[must_use]
    pub fn info(&self, name: &str) -> Option<&TypeInfo> {
        self.types.get(name)
    }

    /// Takes the behaviour scripts of the project by the name of their component, instead of
    /// those it had. A script that no longer loads keeps the fields it had.
    pub fn set_scripts(&mut self, mut scripts: BTreeMap<String, ScriptComponent>) {
        for (name, script) in &mut scripts {
            let last = self.scripts.get_mut(name).filter(|_| !script.is_known());
            if let Some(last) = last {
                script.fields = std::mem::take(&mut last.fields);
                script.refuse = last.refuse.take();
            }
        }
        self.scripts = scripts;
    }

    /// Whether it has behaviour scripts, loaded or not.
    #[must_use]
    pub fn has_scripts(&self) -> bool {
        !self.scripts.is_empty()
    }

    /// The behaviour script that is the component `name`.
    #[must_use]
    pub fn script(&self, name: &str) -> Option<&ScriptComponent> {
        self.scripts.get(name)
    }

    /// The components that are scripts whose fields are known, in name order.
    pub fn script_names(&self) -> impl Iterator<Item = &str> {
        let known = self.scripts.iter().filter(|(_, script)| script.is_known());
        known.map(|(name, _)| name.as_str())
    }

    /// Checks that `name` is a registered type or a behaviour script.
    ///
    /// # Errors
    /// `ATL-PROJECT-0021`, listing the known components.
    pub(crate) fn known(&self, name: &str) -> Result<(), AtlasError> {
        if self.types.contains_key(name) || self.scripts.contains_key(name) {
            return Ok(());
        }
        let mut known: Vec<&str> = self.names().chain(self.script_names()).collect();
        known.sort_unstable();
        let list = if known.is_empty() {
            "none".to_owned()
        } else {
            known.join(", ")
        };
        Err(err!(UNKNOWN_COMPONENT, component = name, known = list))
    }

    /// [`ComponentTypes::check`] for the script `name`. A value alone must fit its field; the
    /// whole component may hold values that no field takes, as its file may (a run warns of them).
    fn check_script(
        name: &str,
        script: &ScriptComponent,
        inside: &[&str],
        value: &Value,
    ) -> Result<(), String> {
        match (inside, value) {
            ([], Value::Struct(_)) => Ok(()),
            ([], _) => Err(format!(
                "{name} is a script, which takes a struct of values"
            )),
            ([field], _) => {
                let stored = [((*field).to_owned(), value.clone())];
                match script.refused(&stored).pop() {
                    Some((_, reason)) => Err(format!("`{name}.{field}`: {reason}")),
                    None => Ok(()),
                }
            }
            ([field, ..], _) => Err(format!("`{name}.{field}` has no fields of its own")),
        }
    }

    /// Checks `value` for the field path `names` (component, then field) of an entity.
    ///
    /// # Errors
    /// The reason, when the component is known and the field or the kind of the value is not
    /// what its type declares.
    pub(crate) fn check(&self, names: &[&str], value: &Value) -> Result<(), String> {
        let Some((name, inside)) = names.split_first() else {
            return Ok(());
        };
        if let Some(script) = self.scripts.get(*name) {
            return Self::check_script(name, script, inside, value);
        }
        let Some(info) = self.types.get(*name) else {
            return Ok(());
        };
        let field = |name: &str| {
            info.fields.iter().find(|f| f.name == name).ok_or_else(|| {
                let known: Vec<&str> = info.fields.iter().map(|f| f.name).collect();
                format!(
                    "{} has no field `{name}`; its fields are: {}",
                    info.name,
                    known.join(", ")
                )
            })
        };
        let kind = |name: &str, value: &Value| {
            let declared = field(name)?;
            if declared.takes(value) {
                Ok(())
            } else {
                Err(format!(
                    "`{}.{name}` is {}, the value does not fit",
                    info.name, declared.type_name
                ))
            }
        };
        match (names.get(1), names.len()) {
            (None, _) => match value {
                Value::Struct(fields) => fields.iter().try_for_each(|(name, v)| kind(name, v)),
                _ => Err(format!("{} is a struct", info.name)),
            },
            (Some(name), 2) => kind(name, value),
            (Some(name), _) => field(name).map(|_| ()),
        }
    }
}
