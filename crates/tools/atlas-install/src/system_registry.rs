//! The current user's registry behind the [`Registry`] trait (INS-3, feature `system`): every
//! call goes through `atlas-platform-glue`, whose key type reaches `HKCU` only, so a key the
//! manifest records under another hive is refused before the operating system sees it.

use atlas_core::{err, AtlasError, Result};
use atlas_platform_glue::registry::{self, RegistryError, UserKey};

use crate::errors::INSTALL_IO;
use crate::scan::{RegValue, Registry};

/// The current user's registry of this machine (`HKCU` only). On a system without a registry
/// every call is `ATL-INSTALL-0007`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SystemRegistry;

/// The coded error of a refused or failed call on `key`.
fn failed(action: &str, key: &str, error: RegistryError) -> AtlasError {
    let detail = match error {
        RegistryError::NotCurrentUser => "Atlas writes only keys under HKCU\\".to_owned(),
        RegistryError::BadKey => "the key has an empty, `.` or `..` part, a part too long or a control character, or fewer than two parts".to_owned(),
        RegistryError::BadName => "the value name is too long or holds a control character".to_owned(),
        RegistryError::BadText => "the text holds a NUL or is too long".to_owned(),
        RegistryError::OtherType(kind) => format!("the value has the registry type {kind}, not text or a number"),
        RegistryError::Os(code) => format!("the system's error {code}"),
        RegistryError::Unsupported => "this system has no registry".to_owned(),
    };
    err!(INSTALL_IO, action = action, path = key, detail = detail)
}

fn user_key(action: &str, key: &str) -> Result<UserKey> {
    UserKey::parse(key).map_err(|error| failed(action, key, error))
}

impl Registry for SystemRegistry {
    fn value_names(&self, key: &str) -> Result<Option<Vec<String>>> {
        let action = "read the registry key";
        registry::value_names(&user_key(action, key)?).map_err(|e| failed(action, key, e))
    }

    fn value(&self, key: &str, name: &str) -> Result<Option<RegValue>> {
        let action = "read a value of the registry key";
        let value =
            registry::value(&user_key(action, key)?, name).map_err(|e| failed(action, key, e))?;
        Ok(value.map(|value| match value {
            registry::RegValue::Text(text) => RegValue::Text(text),
            registry::RegValue::Number(number) => RegValue::Number(number),
        }))
    }

    fn write_value(&mut self, key: &str, name: &str, value: &RegValue) -> Result<()> {
        let action = "write a value of the registry key";
        let value = match value {
            RegValue::Text(text) => registry::RegValue::Text(text.clone()),
            RegValue::Number(number) => registry::RegValue::Number(*number),
        };
        registry::set_value(&user_key(action, key)?, name, &value)
            .map_err(|e| failed(action, key, e))
    }

    fn delete_value(&mut self, key: &str, name: &str) -> Result<bool> {
        let action = "remove a value of the registry key";
        registry::delete_value(&user_key(action, key)?, name).map_err(|e| failed(action, key, e))
    }

    fn delete_key(&mut self, key: &str) -> Result<bool> {
        let action = "remove the registry key";
        registry::delete_tree(&user_key(action, key)?).map_err(|e| failed(action, key, e))
    }

    fn delete_empty_key(&mut self, key: &str) -> Result<bool> {
        let action = "remove the empty registry key";
        registry::delete_empty_key(&user_key(action, key)?).map_err(|e| failed(action, key, e))
    }

    fn machine_class(&self, extension: &str) -> Result<Option<String>> {
        let action = "read the machine's program for";
        registry::machine_class(extension).map_err(|e| failed(action, extension, e))
    }

    fn associations_changed(&mut self) {
        registry::associations_changed();
    }
}
