//! The component types the host knows, so `scene.entity.set` can refuse a value of the wrong
//! kind for a reflected field. A name the host does not know is accepted as it is.

use std::collections::BTreeMap;

use atlas_core::{err, AtlasError};
use atlas_reflect::{Describe, TypeInfo, Value};

use crate::errors::UNKNOWN_COMPONENT;

/// Reflected component types by name.
#[derive(Clone, Debug, Default)]
pub struct ComponentTypes {
    types: BTreeMap<String, TypeInfo>,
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

    /// The type named `name`.
    ///
    /// # Errors
    /// `ATL-PROJECT-0021`, listing the known types.
    pub(crate) fn known(&self, name: &str) -> Result<&TypeInfo, AtlasError> {
        self.types.get(name).ok_or_else(|| {
            let known: Vec<&str> = self.types.keys().map(String::as_str).collect();
            let list = if known.is_empty() {
                "none".to_owned()
            } else {
                known.join(", ")
            };
            err!(UNKNOWN_COMPONENT, component = name, known = list)
        })
    }

    /// Checks `value` for the field path `names` (component, then field) of an entity.
    ///
    /// # Errors
    /// The reason, when the component is known and the field or the kind of the value is not
    /// what its type declares.
    pub(crate) fn check(&self, names: &[&str], value: &Value) -> Result<(), String> {
        let Some(info) = names.first().and_then(|name| self.types.get(*name)) else {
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
