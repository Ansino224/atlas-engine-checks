//! The `.atl` association (INS-10, section 10.1 of the beta installer design). The classes are a
//! test key and the registry is in memory: nothing here reads or writes the person's classes.
//! The one test over the system's registry writes under a key of its own and removes it.

use std::path::PathBuf;

use crate::association::{class_key, extension_key};
use crate::install_tests::{assert_exact, payload, Machine, CLASSES, V1};
use crate::{
    association_owner, install, read_manifest, uninstall, Group, Keep, Manifest, MemoryRegistry,
    RegKind, RegValue, Registration, Registry, UninstallRequest, Watch, DOCUMENT_CLASS,
};

const V2: &str = "0.1.0-beta.2";
const OTHER: &str = "Other.Template";

fn text(text: &str) -> RegValue {
    RegValue::Text(text.to_owned())
}

/// What `registry` holds under the classes: key, name, text.
fn held(registry: &dyn Registry) -> Vec<(String, String, RegValue)> {
    let class = class_key(CLASSES);
    let keys = [
        extension_key(CLASSES),
        class.clone(),
        format!(r"{class}\DefaultIcon"),
        format!(r"{class}\shell\open\command"),
    ];
    let mut out = Vec::new();
    for key in keys {
        for name in registry.value_names(&key).unwrap().unwrap_or_default() {
            let value = registry.value(&key, &name).unwrap().unwrap();
            out.push((key.clone(), name, value));
        }
    }
    out
}

/// The values of section 10.1 for the Hub of `machine`.
fn wanted(machine: &Machine) -> Vec<(String, String, RegValue)> {
    let hub = machine.root.join("hub").join("atlas-hub.exe");
    let hub = hub.display();
    [
        (r".atl", "", DOCUMENT_CLASS.to_owned()),
        (r".atl", "Content Type", "text/plain".to_owned()),
        (r".atl", "PerceivedType", "text".to_owned()),
        (r"AtlasEngine.Document", "", "Atlas document".to_owned()),
        (
            r"AtlasEngine.Document\DefaultIcon",
            "",
            format!("\"{hub}\",1"),
        ),
        (
            r"AtlasEngine.Document\shell\open\command",
            "",
            format!("\"{hub}\" --open \"%1\""),
        ),
    ]
    .map(|(key, name, value)| {
        (
            format!(r"{CLASSES}\{key}"),
            name.to_owned(),
            RegValue::Text(value),
        )
    })
    .to_vec()
}

fn recorded(manifest: &Manifest) -> Vec<Registration> {
    let hub = manifest.groups().iter().find(|e| e.group == Group::Hub);
    let all = hub.unwrap().registrations.iter();
    all.filter(|r| r.location.starts_with(CLASSES))
        .cloned()
        .collect()
}

fn remove(machine: &mut Machine, keep: Keep) {
    let request = UninstallRequest {
        root: machine.root.clone(),
        keep,
        projects: Vec::new(),
        traces: Watch::default(),
        states: Vec::new(),
    };
    let done = uninstall(&request, &mut machine.registry).unwrap();
    assert!(done.finished(), "{:?}", done.locked);
}

/// A registry that refuses a value the manifest on disk does not name yet.
struct Witness {
    inner: MemoryRegistry,
    root: PathBuf,
    written: usize,
}

impl Registry for Witness {
    fn value_names(&self, key: &str) -> atlas_core::Result<Option<Vec<String>>> {
        self.inner.value_names(key)
    }
    fn value(&self, key: &str, name: &str) -> atlas_core::Result<Option<RegValue>> {
        self.inner.value(key, name)
    }
    fn write_value(&mut self, key: &str, name: &str, value: &RegValue) -> atlas_core::Result<()> {
        if key.starts_with(CLASSES) {
            self.written += 1;
            let known = recorded(&read_manifest(&self.root).unwrap());
            let named = known.iter().any(|r| match r.kind {
                RegKind::RegistryValue => r.location == key && r.value == name,
                _ => key == r.location || key.starts_with(&format!(r"{}\", r.location)),
            });
            assert!(named, "{key} `{name}` is written before it is recorded");
        }
        self.inner.write_value(key, name, value)
    }
    fn delete_value(&mut self, key: &str, name: &str) -> atlas_core::Result<bool> {
        self.inner.delete_value(key, name)
    }
    fn delete_key(&mut self, key: &str) -> atlas_core::Result<bool> {
        self.inner.delete_key(key)
    }
    fn delete_empty_key(&mut self, key: &str) -> atlas_core::Result<bool> {
        self.inner.delete_empty_key(key)
    }
    fn machine_class(&self, extension: &str) -> atlas_core::Result<Option<String>> {
        self.inner.machine_class(extension)
    }
    fn associations_changed(&mut self) {
        self.inner.associations_changed();
    }
}

#[cfg(windows)]
#[test]
fn association_values_are_in_the_manifest_before_written() {
    let machine = Machine::new("association-recorded");
    let request = machine.request(&payload(machine.dir.path(), V1));
    let mut witness = Witness {
        inner: MemoryRegistry::new(),
        root: machine.root.clone(),
        written: 0,
    };
    let done = install(&request, &mut witness).unwrap();
    assert_eq!(witness.written, 6);
    assert_eq!(done.association_kept, None);
    assert_eq!(held(&witness), wanted(&machine));
    assert_eq!(witness.inner.associations_told(), 1);
    let extension = extension_key(CLASSES);
    let value = |name| Registration::new(RegKind::RegistryValue, &extension, name).unwrap();
    assert_eq!(
        recorded(&done.manifest),
        [
            value(""),
            value("Content Type"),
            value("PerceivedType"),
            Registration::new(RegKind::RegistryKey, &class_key(CLASSES), "").unwrap(),
        ]
    );
}

#[cfg(windows)]
#[test]
fn uninstall_removes_the_association() {
    let mut machine = Machine::new("association-removed");
    machine.install(&payload(machine.dir.path(), V1)).unwrap();
    assert_exact(&machine);
    // The Hub kept: its association stays too.
    remove(&mut machine, Keep::parse("hub").unwrap());
    assert_eq!(held(&machine.registry), wanted(&machine));
    remove(&mut machine, Keep::nothing());
    assert!(machine.registry.is_empty(), "{:?}", machine.registry);
    assert_eq!(machine.registry.associations_told(), 2, "made, then gone");
}

/// What other programs put beside ours stays, and so does a value they changed.
#[cfg(windows)]
#[test]
fn uninstall_leaves_what_others_wrote() {
    let mut machine = Machine::new("association-beside");
    let extension = extension_key(CLASSES);
    let list = format!(r"{extension}\OpenWithProgids");
    machine
        .registry
        .set(&extension, "PerceivedType", "document");
    machine.install(&payload(machine.dir.path(), V1)).unwrap();
    assert_eq!(
        machine.registry.value(&extension, "PerceivedType").unwrap(),
        Some(text("document")),
        "a value already there is not ours"
    );
    machine.registry.set(&list, OTHER, "");
    machine.registry.set(&extension, "", OTHER);
    remove(&mut machine, Keep::nothing());
    assert_eq!(
        held(&machine.registry),
        [
            (extension.clone(), String::new(), text(OTHER)),
            (extension, "PerceivedType".to_owned(), text("document")),
        ]
    );
    assert!(machine.registry.value_names(&list).unwrap().is_some());
}

#[cfg(windows)]
#[test]
fn another_programs_association_is_kept() {
    for for_everyone in [false, true] {
        let mut machine = Machine::new("association-kept");
        let extension = extension_key(CLASSES);
        if for_everyone {
            machine.registry.set_machine_class(".atl", OTHER);
        } else {
            machine.registry.set(&extension, "", OTHER);
        }
        let before = held(&machine.registry);
        let zip = payload(machine.dir.path(), V1);
        let done = machine.install(&zip).unwrap();
        assert_eq!(done.association_kept.as_deref(), Some(OTHER));
        assert_eq!(recorded(&done.manifest), []);
        assert_eq!(held(&machine.registry), before, "nothing is written");
        assert_eq!(machine.registry.associations_told(), 0);

        // The person ticks the box: the same install again takes it.
        let mut request = machine.request(&zip);
        request.take_association = true;
        let done = install(&request, &mut machine.registry).unwrap();
        assert_eq!(done.association_kept, None);
        assert_eq!(held(&machine.registry), wanted(&machine));
        remove(&mut machine, Keep::nothing());
        assert!(machine.registry.is_empty(), "{:?}", machine.registry);
    }
}

/// A program that took `.atl` after an install keeps it at the next one, which still records
/// what the first left, so the uninstall finds it.
#[cfg(windows)]
#[test]
fn an_association_taken_later_is_not_taken_back() {
    let mut machine = Machine::new("association-later");
    let extension = extension_key(CLASSES);
    machine.install(&payload(machine.dir.path(), V1)).unwrap();
    machine.registry.set(&extension, "", OTHER);
    machine.registry.remove_value(&extension, "Content Type");
    let done = machine.install(&payload(machine.dir.path(), V2)).unwrap();
    assert_eq!(done.association_kept.as_deref(), Some(OTHER));
    assert_eq!(recorded(&done.manifest).len(), 2, "{:?}", done.manifest);
    remove(&mut machine, Keep::nothing());
    assert_eq!(
        held(&machine.registry),
        [(extension, String::new(), text(OTHER))]
    );
}

#[test]
fn the_owner_is_the_persons_class_then_the_machines() {
    let mut registry = MemoryRegistry::new();
    let extension = extension_key(CLASSES);
    assert_eq!(association_owner(&registry, CLASSES), None);
    registry.set_machine_class(".atl", OTHER);
    assert_eq!(association_owner(&registry, CLASSES), Some(OTHER.into()));
    // The person's own class wins over the machine's; ours in any letter case is ours.
    registry.set(&extension, "", "atlasengine.document");
    assert_eq!(association_owner(&registry, CLASSES), None);
    registry.set(&extension, "", "");
    assert_eq!(association_owner(&registry, CLASSES), Some(OTHER.into()));
    // What is not text is somebody's.
    let number = RegValue::Number(1);
    registry.write_value(&extension, "", &number).unwrap();
    assert!(association_owner(&registry, CLASSES).is_some());
}

/// The whole round over the system's registry, under a key of the test's own.
#[cfg(windows)]
#[test]
fn the_association_round_trips_in_the_system_registry() {
    struct Own(String);
    impl Drop for Own {
        fn drop(&mut self) {
            let _ = crate::SystemRegistry.delete_key(&self.0);
        }
    }
    let pid = std::process::id();
    let own = Own(format!(r"HKCU\Software\AtlasEngineTest-{pid}-association"));
    let _ = crate::SystemRegistry.delete_key(&own.0);
    let machine = Machine::new("association-system");
    let mut request = machine.request(&payload(machine.dir.path(), V1));
    request.places.uninstall_key = format!(r"{}\Uninstall", own.0);
    request.places.classes_key = format!(r"{}\Classes", own.0);
    // The machine this runs on may give `.atl` to another program.
    request.take_association = true;
    let mut registry = crate::SystemRegistry;
    install(&request, &mut registry).unwrap();
    let command = format!(
        r"{}\AtlasEngine.Document\shell\open\command",
        request.places.classes_key
    );
    let hub = machine.root.join("hub").join("atlas-hub.exe");
    assert_eq!(
        registry.value(&command, "").unwrap(),
        Some(text(&format!("\"{}\" --open \"%1\"", hub.display())))
    );
    let request = UninstallRequest {
        root: machine.root.clone(),
        keep: Keep::nothing(),
        projects: Vec::new(),
        traces: Watch::default(),
        states: Vec::new(),
    };
    assert!(uninstall(&request, &mut registry).unwrap().finished());
    for key in [".atl", "AtlasEngine.Document"] {
        let key = format!(r"{}\Classes\{key}", own.0);
        assert_eq!(registry.value_names(&key).unwrap(), None, "{key}");
    }
}
