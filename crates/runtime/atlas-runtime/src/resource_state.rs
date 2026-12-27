//! The native resources a project declares (SV-3, save-games design 19.5), and with saves the
//! section `resources` of a save (format `resource_state`).
//!
//! - `Project::save_resource::<T>()`: `T` is state. A save writes it by its reflected name, a load
//!   puts it back, and a save without it removes it, as at the start of a run.
//! - `Project::fresh_resource::<T>(reason)`: `T` is made again from the rest of the state. A load
//!   removes it, so the system that makes it builds it as at the start.
//! - A save of a run that holds a resource of neither list, whose type is not of an engine crate,
//!   is refused (`ATL-SAVE-0011`, naming the type and the two calls): the refusal comes at the
//!   first save a developer makes. A crate is of the engine when its name starts with `atlas_`
//!   (not `atlas_pkg_`), or it is `core`, `alloc` or `std`.
//!
//! ```text
//! //! atlas resource_state 1
//! { resources: [ { name: "Tally", value: { count: 4, total: 12.5 } } ] }
//! ```

use atlas_core::{AtlasError, Resources, Result};
use atlas_reflect::{Describe, Value};

/// A step of a load that puts one resource in place.
pub(crate) type Put = Box<dyn FnOnce(&mut Resources) + Send>;

/// A resource a save keeps.
#[cfg_attr(
    not(feature = "saves"),
    expect(dead_code, reason = "only a run with saves reads the declarations")
)]
#[derive(Clone)]
pub(crate) struct Kept {
    /// Its reflected name, which the section uses.
    pub(crate) name: &'static str,
    /// `std::any::type_name` of its type.
    pub(crate) type_name: &'static str,
    /// Its value now, when the run holds it.
    pub(crate) capture: fn(&Resources) -> Option<Value>,
    /// The step that puts a saved value in place, or why the value does not fit the type.
    pub(crate) read: fn(&Value) -> Result<Put>,
    /// Removes it.
    pub(crate) remove: fn(&mut Resources),
}

/// A resource a load removes.
#[cfg_attr(
    not(feature = "saves"),
    expect(dead_code, reason = "only a run with saves reads the declarations")
)]
#[derive(Clone)]
pub(crate) struct Fresh {
    /// `std::any::type_name` of its type.
    pub(crate) type_name: &'static str,
    /// Why it is made again (the project's words).
    pub(crate) reason: String,
    /// Removes it.
    pub(crate) remove: fn(&mut Resources),
}

/// What a project declares of its resources; a resource of a run with saves.
#[derive(Clone, Default)]
pub(crate) struct Declared {
    pub(crate) kept: Vec<Kept>,
    pub(crate) fresh: Vec<Fresh>,
}

impl std::fmt::Debug for Declared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let kept: Vec<&str> = self.kept.iter().map(|k| k.name).collect();
        let fresh: Vec<(&str, &str)> = self
            .fresh
            .iter()
            .map(|f| (f.type_name, f.reason.as_str()))
            .collect();
        f.debug_struct("Declared")
            .field("kept", &kept)
            .field("fresh", &fresh)
            .finish()
    }
}

impl Declared {
    /// Whether the type of `type_name` is declared already.
    fn has(&self, type_name: &str) -> bool {
        self.kept.iter().any(|k| k.type_name == type_name)
            || self.fresh.iter().any(|f| f.type_name == type_name)
    }

    /// Keeps `T` in a save.
    ///
    /// # Errors
    /// `InvalidArgument` for a type or a reflected name declared already.
    pub(crate) fn keep<T: Describe + Default>(&mut self) -> Result<()> {
        let (name, type_name) = (T::type_info().name, std::any::type_name::<T>());
        if self.has(type_name) || self.kept.iter().any(|k| k.name == name) {
            return Err(twice(type_name));
        }
        self.kept.push(Kept {
            name,
            type_name,
            capture: |resources| resources.get::<T>().map(atlas_reflect::Reflect::to_value),
            read: |value| {
                let mut made = T::default();
                atlas_reflect::Reflect::apply(&mut made, value)?;
                Ok(Box::new(move |resources: &mut Resources| {
                    resources.insert(made);
                }))
            },
            remove: |resources| {
                resources.remove::<T>();
            },
        });
        Ok(())
    }

    /// Makes `T` again at a load, for `reason`.
    ///
    /// # Errors
    /// `InvalidArgument` for a type declared already.
    pub(crate) fn fresh<T: std::any::Any + Send + Sync>(&mut self, reason: &str) -> Result<()> {
        let type_name = std::any::type_name::<T>();
        if self.has(type_name) {
            return Err(twice(type_name));
        }
        self.fresh.push(Fresh {
            type_name,
            reason: reason.to_owned(),
            remove: |resources| {
                resources.remove::<T>();
            },
        });
        Ok(())
    }
}

fn twice(type_name: &str) -> AtlasError {
    AtlasError::InvalidArgument(format!(
        "the resource `{type_name}` (or its reflected name) is declared twice"
    ))
}

#[cfg_attr(
    not(feature = "saves"),
    expect(dead_code, reason = "only a save asks it")
)]
/// Whether a type is of an engine crate: every path in its name starts at `core`, `alloc`, `std`
/// or a crate `atlas_*` that is not a package (`atlas_pkg_*`).
pub(crate) fn of_the_engine(type_name: &str) -> bool {
    type_name
        .split(|c: char| !(c.is_alphanumeric() || c == '_' || c == ':'))
        .filter(|part| part.contains("::"))
        .all(|path| {
            let root = path.split("::").next().unwrap_or_default();
            matches!(root, "core" | "alloc" | "std")
                || (root.starts_with("atlas_") && !root.starts_with("atlas_pkg_"))
        })
}

#[cfg(feature = "saves")]
pub(crate) use saved::{check, RESOURCES};
#[cfg(all(test, feature = "saves"))]
pub(crate) use saved::{resource_state_of, resource_state_text};

#[cfg(feature = "saves")]
mod saved {
    use atlas_core::{err, AtlasError, Diagnostic, Result};
    use atlas_format::{Document, Header};
    use atlas_reflect::Value;
    use atlas_replay::{own_text, read_own_text};
    use atlas_save::errors::{BAD_WORLD, PARTS_AFRESH, UNSAVED};
    use atlas_sim::Simulation;

    use super::{of_the_engine, Declared, Put};
    use crate::run_state::{Read, Saved, StateSection};

    /// The document type in the header.
    const RESOURCE_STATE_TYPE: &str = "resource_state"; // fixed: the format name of formats.toml
    /// The version this build writes and reads.
    pub(crate) const RESOURCE_STATE_VERSION: u32 = 1; // fixed: the schema version of the section

    /// The resources the project declared as state.
    #[rustfmt::skip]
    pub(crate) const RESOURCES: StateSection = StateSection { // fixed: the section of the resources
        name: "resources",
        capture,
        read,
    };

    /// Refuses a run that holds a resource of the project it did not declare.
    pub(crate) fn check(sim: &Simulation) -> Result<()> {
        let declared = sim.resources.get::<Declared>();
        let known = |name: &str| declared.is_some_and(|d| d.has(name));
        match sim
            .resources
            .type_names()
            .into_iter()
            .find(|name| !of_the_engine(name) && !known(name))
        {
            None => Ok(()),
            Some(name) => Err(err!(
                UNSAVED,
                owner = "the native code of the project",
                value = name,
                reason = "is a resource that no save keeps and no load makes again: declare it \
                          with `Project::save_resource::<T>()` or \
                          `Project::fresh_resource::<T>(reason)`"
            )),
        }
    }

    fn capture(sim: &Simulation) -> Result<Option<Vec<u8>>> {
        check(sim)?;
        let declared = sim.resources.get::<Declared>();
        let Some(declared) = declared.filter(|d| !d.kept.is_empty()) else {
            return Ok(None);
        };
        let kept = declared.kept.iter();
        let resources = kept
            .filter_map(|k| Some((k.name.to_owned(), (k.capture)(&sim.resources)?)))
            .collect::<Vec<_>>();
        resource_state_text(&resources).map(|text| Some(text.into_bytes()))
    }

    fn read(saved: &Saved<'_>, sim: &Simulation) -> Result<Read> {
        let mut values = match saved.bytes {
            Some(bytes) => resource_state_of(saved.file, bytes)?,
            None => Vec::new(),
        };
        let declared = sim.resources.get::<Declared>();
        let mut puts: Vec<Put> = Vec::new();
        let mut removes = Vec::new();
        let mut warnings: Vec<Diagnostic> = Vec::new();
        let mut warn = |name: &str, parts: String| {
            let warning = err!(PARTS_AFRESH, file = saved.file, parts = parts);
            let subject = format!("resources:{name}");
            warnings.push(warning.to_diagnostic().with_subject(subject));
        };
        let afresh = saved.bytes.is_none() && declared.is_some_and(|d| !d.kept.is_empty());
        if let Some(declared) = declared {
            for kept in &declared.kept {
                removes.push(kept.remove);
                let Some(at) = values.iter().position(|(name, _)| name == kept.name) else {
                    continue;
                };
                let (_, value) = values.remove(at);
                match (kept.read)(&value) {
                    Ok(put) => puts.push(put),
                    Err(error) => {
                        warn(kept.name, format!("the resource `{}` ({error})", kept.name));
                    }
                }
            }
            removes.extend(declared.fresh.iter().map(|f| f.remove));
        }
        for (name, _) in &values {
            let name: String = name.chars().take(120).collect();
            warn(
                &name,
                format!("the resource `{name}` (no longer in the game)"),
            );
        }
        Ok(Read {
            apply: Box::new(move |sim| {
                for remove in removes {
                    remove(&mut sim.resources);
                }
                for put in puts {
                    put(&mut sim.resources);
                }
                Ok(())
            }),
            afresh,
            warnings,
        })
    }

    /// The text of the resources, by reflected name.
    ///
    /// # Errors
    /// The errors of writing a document.
    pub(crate) fn resource_state_text(resources: &[(String, Value)]) -> Result<String> {
        let list = resources
            .iter()
            .map(|(name, value)| {
                Value::Struct(vec![
                    ("name".to_owned(), Value::Str(name.clone())),
                    ("value".to_owned(), value.clone()),
                ])
            })
            .collect();
        own_text(&Document {
            header: Header {
                doc_type: RESOURCE_STATE_TYPE.to_owned(),
                version: RESOURCE_STATE_VERSION,
                schema: None,
            },
            value: Value::Struct(vec![("resources".to_owned(), Value::List(list))]),
        })
    }

    /// Reads the section of the save `file`.
    ///
    /// # Errors
    /// `ATL-SAVE-0010` for a section that is not this document or names a resource twice; the
    /// errors of the format.
    pub(crate) fn resource_state_of(file: &str, bytes: &[u8]) -> Result<Vec<(String, Value)>> {
        let bad = || -> AtlasError {
            let reason = "its resources section is not a resource state";
            err!(BAD_WORLD, file = file, reason = reason)
        };
        let text = std::str::from_utf8(bytes).map_err(|_| bad())?;
        let document = read_own_text(file, text)?;
        if document.header.doc_type != RESOURCE_STATE_TYPE {
            return Err(bad());
        }
        document.expect_version(file, RESOURCE_STATE_VERSION)?;
        let Some(Value::List(list)) = document.value.field("resources") else {
            return Err(bad());
        };
        let mut out: Vec<(String, Value)> = Vec::with_capacity(list.len());
        for item in list {
            let (Some(Value::Str(name)), Some(value)) = (item.field("name"), item.field("value"))
            else {
                return Err(bad());
            };
            if out.iter().any(|(n, _)| n == name) {
                return Err(bad());
            }
            out.push((name.clone(), value.clone()));
        }
        Ok(out)
    }
}

#[cfg(all(test, feature = "saves"))]
#[path = "resource_state_text_tests.rs"]
mod tests;
