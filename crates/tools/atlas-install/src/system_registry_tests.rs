//! The `Registry` trait's writes (INS-3): the in-memory registry and, on Windows, the system's
//! (`HKCU` only, through `atlas-platform-glue`) behave alike. The system test writes only under a
//! key of its own, `HKCU\Software\AtlasEngineTest-<pid>-<test>`, and removes it.

use crate::{MemoryRegistry, RegValue, Registry};

/// The same steps on any registry, under `key`, which starts absent.
fn behaves(registry: &mut dyn Registry, key: &str) {
    assert_eq!(registry.value_names(key).unwrap(), None);
    assert_eq!(registry.value(key, "DisplayName").unwrap(), None);
    let name = RegValue::Text("Atlas Engine".to_owned());
    registry.write_value(key, "DisplayName", &name).unwrap();
    registry
        .write_value(key, "EstimatedSize", &RegValue::Number(1234))
        .unwrap();
    assert_eq!(registry.value(key, "DisplayName").unwrap(), Some(name));
    assert_eq!(
        registry.value(key, "EstimatedSize").unwrap(),
        Some(RegValue::Number(1234))
    );
    assert_eq!(
        registry.value_names(key).unwrap(),
        Some(vec!["DisplayName".to_owned(), "EstimatedSize".to_owned()])
    );
    assert!(registry.delete_value(key, "DisplayName").unwrap());
    assert!(!registry.delete_value(key, "DisplayName").unwrap());
    assert_eq!(
        registry.value_names(key).unwrap(),
        Some(vec!["EstimatedSize".to_owned()])
    );
    let sub = format!(r"{key}\Sub");
    registry
        .write_value(&sub, "Deep", &RegValue::Number(1))
        .unwrap();
    assert!(!registry.delete_empty_key(key).unwrap(), "it holds a value");
    registry.delete_value(key, "EstimatedSize").unwrap();
    assert!(!registry.delete_empty_key(key).unwrap(), "and a subkey");
    registry.delete_value(&sub, "Deep").unwrap();
    assert!(registry.delete_empty_key(&sub).unwrap());
    registry
        .write_value(&sub, "Deep", &RegValue::Number(1))
        .unwrap();
    assert!(registry.delete_key(key).unwrap());
    assert_eq!(registry.value_names(key).unwrap(), None);
    assert_eq!(registry.value_names(&sub).unwrap(), None);
    assert!(!registry.delete_key(key).unwrap());
}

#[test]
fn memory_registry_writes_and_removes() {
    let mut registry = MemoryRegistry::new();
    behaves(&mut registry, r"HKCU\Software\AtlasEngineTest");
    assert!(registry.is_empty());
}

#[cfg(windows)]
#[test]
fn system_registry_round_trips_under_hkcu() {
    let key = format!(
        r"HKCU\Software\AtlasEngineTest-{}-install",
        std::process::id()
    );
    let mut registry = crate::SystemRegistry;
    let _ = registry.delete_key(&key);
    behaves(&mut registry, &key);
    assert_eq!(registry.value_names(&key).unwrap(), None);
}

#[test]
fn system_registry_refuses_a_machine_key() {
    let mut registry = crate::SystemRegistry;
    let key = r"HKLM\Software\AtlasEngineTest";
    let one = RegValue::Number(1);
    for error in [
        registry.write_value(key, "x", &one).err(),
        registry.value(key, "x").err(),
        registry.value_names(key).err(),
        registry.delete_key(key).err(),
        registry.delete_empty_key(key).err(),
    ] {
        assert_eq!(
            error.map(|e| e.code().to_string()).as_deref(),
            Some("ATL-INSTALL-0007")
        );
    }
}
