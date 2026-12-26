//! The `.atl` association of the person (INS-10, section 10.1 of the beta installer design): the
//! values under `HKCU\Software\Classes` that give `.atl` files the Atlas document icon and open
//! them with the Hub (`atlas-hub --open <file>`).
//!
//! `.atl` is never taken from another program without the person's word
//! ([`association_owner`], `InstallRequest::take_association`). Under `.atl` each value is
//! recorded on its own, because other programs may write beside ours; the class
//! `AtlasEngine.Document` is ours whole. An uninstall removes a value only while it still says
//! what the install wrote ([`taken_over`]). The person's own choice in Windows (`UserChoice`) is
//! never written or read.

#[cfg(feature = "payload")]
use crate::manifest::{RegKind, Registration};
use crate::scan::{RegValue, Registry};

/// The person's classes.
pub const CLASSES_KEY: &str = r"HKCU\Software\Classes"; // fixed: design section 10.1
/// The class (`ProgID`) of every Atlas document.
pub const DOCUMENT_CLASS: &str = "AtlasEngine.Document"; // fixed: design section 10.1
/// The extension of every Atlas document.
pub(crate) const EXTENSION: &str = ".atl"; // fixed: ADR 0017
/// The values of the extension's key: its class, then what other programs may read of it.
const EXTENSION_VALUES: [(&str, &str); 3] = [
    ("", DOCUMENT_CLASS),
    ("Content Type", "text/plain"),
    ("PerceivedType", "text"),
]; // fixed: design section 10.1
/// What the owner of an extension is called when the registry does not say it as text.
const UNNAMED: &str = "another program"; // fixed: a message part

/// The key of the extension under `classes`.
pub(crate) fn extension_key(classes: &str) -> String {
    format!(r"{classes}\{EXTENSION}")
}

/// The key of the document class under `classes`.
#[cfg(feature = "payload")]
pub(crate) fn class_key(classes: &str) -> String {
    format!(r"{classes}\{DOCUMENT_CLASS}")
}

/// The class of the other program that opens `.atl` files, as the person's classes (the key
/// `classes`) say or else the machine's; `None` when none does or Atlas already does. What cannot
/// be read counts as another program's.
#[must_use]
pub fn association_owner(registry: &dyn Registry, classes: &str) -> Option<String> {
    let mut class = match registry.value(&extension_key(classes), "") {
        Ok(Some(RegValue::Text(class))) => class,
        Ok(None) => String::new(),
        Ok(Some(RegValue::Number(_))) | Err(_) => return Some(UNNAMED.to_owned()),
    };
    if class.is_empty() {
        class = match registry.machine_class(EXTENSION) {
            Ok(class) => class.unwrap_or_default(),
            Err(_) => return Some(UNNAMED.to_owned()),
        };
    }
    (!class.is_empty() && !class.eq_ignore_ascii_case(DOCUMENT_CLASS)).then_some(class)
}

/// Whether the value `name` of the extension's key `key` no longer says what an install writes:
/// another program or the person changed it, so it is not ours to remove.
pub(crate) fn taken_over(registry: &dyn Registry, key: &str, name: &str) -> bool {
    let written = EXTENSION_VALUES.iter().find(|(known, _)| *known == name);
    let (true, Some((_, text))) = (is_extension_key(key), written) else {
        return false;
    };
    match registry.value(key, name) {
        Ok(Some(value)) => value != RegValue::Text((*text).to_owned()),
        Ok(None) => false,
        Err(_) => true,
    }
}

/// Whether `key` is the extension's key of some classes key.
pub(crate) fn is_extension_key(key: &str) -> bool {
    key.rsplit('\\').next() == Some(EXTENSION)
}

/// Whether a registration at `key` is part of the association.
pub(crate) fn is_association(key: &str) -> bool {
    is_extension_key(key) || key.rsplit('\\').next() == Some(DOCUMENT_CLASS)
}

/// The association an install makes.
#[cfg(feature = "payload")]
pub(crate) struct Association {
    /// The values to write: key, name, text.
    pub(crate) values: Vec<(String, &'static str, String)>,
    /// What the manifest records of it, before any value is written.
    pub(crate) records: Vec<Registration>,
    /// The other program that keeps `.atl`.
    pub(crate) kept: Option<String>,
}

#[cfg(feature = "payload")]
impl Association {
    /// What an install with the Hub at `hub` makes under `classes`; `old` is what the manifest of
    /// the install before it records, and `take` says the person gave `.atl` to Atlas.
    ///
    /// # Errors
    /// `ATL-INSTALL-0001` for a classes key the manifest does not take.
    pub(crate) fn plan(
        registry: &dyn Registry,
        classes: &str,
        hub: &str,
        old: &[Registration],
        take: bool,
    ) -> atlas_core::Result<Self> {
        let (extension, class) = (extension_key(classes), class_key(classes));
        let value = |name| Registration::new(RegKind::RegistryValue, &extension, name);
        let whole = Registration::new(RegKind::RegistryKey, &class, "")?;
        let mut plan = Self {
            values: Vec::new(),
            records: Vec::new(),
            kept: association_owner(registry, classes).filter(|_| !take),
        };
        if plan.kept.is_some() {
            // Nothing is written; what an earlier install left here is still ours to remove.
            for (name, text) in EXTENSION_VALUES {
                let record = value(name)?;
                let still = registry.value(&extension, name);
                if old.contains(&record)
                    && matches!(still, Ok(Some(RegValue::Text(now))) if now == text)
                {
                    plan.records.push(record);
                }
            }
            if old.contains(&whole) && registry.value_names(&class)?.is_some() {
                plan.records.push(whole);
            }
            return Ok(plan);
        }
        for (name, text) in EXTENSION_VALUES {
            let record = value(name)?;
            // The class is the association itself; a type another program wrote stays its own.
            let ours = name.is_empty()
                || match registry.value(&extension, name) {
                    Ok(None) => true,
                    Ok(Some(RegValue::Text(now))) => now == text && old.contains(&record),
                    _ => false,
                };
            if ours {
                plan.values.push((extension.clone(), name, text.to_owned()));
                plan.records.push(record);
            }
        }
        plan.records.push(whole);
        for (below, text) in [
            ("", "Atlas document".to_owned()),
            (r"\DefaultIcon", format!("\"{hub}\",1")),
            (r"\shell\open\command", format!("\"{hub}\" --open \"%1\"")),
        ] {
            plan.values.push((format!("{class}{below}"), "", text));
        }
        Ok(plan)
    }

    /// Writes the values and tells the system once; nothing when another program keeps `.atl`.
    ///
    /// # Errors
    /// When the registry refuses.
    pub(crate) fn write(&self, registry: &mut dyn Registry) -> atlas_core::Result<()> {
        for (key, name, text) in &self.values {
            registry.write_value(key, name, &RegValue::Text(text.clone()))?;
        }
        if !self.values.is_empty() {
            registry.associations_changed();
        }
        Ok(())
    }
}
