//! The registry under `HKEY_CURRENT_USER` (INS-3): the type that refuses every other hive, the
//! invalid-argument surface of ADR 0040 decision 3, and on Windows real values under a key of the
//! test's own (`HKCU\Software\AtlasEngineTest-<pid>-<test>`), removed by the test.

use crate::registry::{
    associations_changed, delete_empty_key, delete_tree, delete_value, machine_class, set_value,
    value, value_names, RegValue, RegistryError, UserKey, MAX_KEY_PART, MAX_TEXT, MAX_VALUE_NAME,
};

/// A key of the test's own under `HKCU\Software`, removed with its tree when dropped.
struct TestKey(UserKey);

impl TestKey {
    fn new(test: &str) -> Self {
        let key = UserKey::parse(&format!(
            r"HKCU\Software\AtlasEngineTest-{}-{test}",
            std::process::id()
        ))
        .unwrap();
        // A key left by a killed run of the same process id starts empty.
        let _ = delete_tree(&key);
        Self(key)
    }
}

impl Drop for TestKey {
    fn drop(&mut self) {
        let _ = delete_tree(&self.0);
    }
}

#[test]
fn registry_refuses_a_machine_key() {
    for other in [
        r"HKLM\Software\AtlasEngine",
        r"HKEY_LOCAL_MACHINE\Software\AtlasEngine",
        r"HKU\S-1-5-18\Software\AtlasEngine",
        r"HKCR\AtlasEngine\Shell",
        r"Software\AtlasEngine",
        r"\Software\AtlasEngine",
        r"HKCUX\Software\AtlasEngine",
        "",
    ] {
        assert_eq!(
            UserKey::parse(other),
            Err(RegistryError::NotCurrentUser),
            "{other:?}"
        );
    }
    let key = UserKey::parse(r"HKCU\Software\AtlasEngine").unwrap();
    assert_eq!(key.path(), r"Software\AtlasEngine");
    assert_eq!(key.location(), r"HKCU\Software\AtlasEngine");
    let long = UserKey::parse(r"HKEY_CURRENT_USER\Software\AtlasEngine").unwrap();
    assert_eq!(long, key);
    assert_eq!(UserKey::parse(r"hkcu\Software\AtlasEngine").unwrap(), key);
    // The hive itself and one key straight under it are never a target: a tree delete there
    // would take another program's settings.
    assert_eq!(UserKey::parse(r"HKCU\Software"), Err(RegistryError::BadKey));
    assert_eq!(UserKey::parse("HKCU"), Err(RegistryError::NotCurrentUser));
    assert_eq!(UserKey::parse(r"HKCU\"), Err(RegistryError::BadKey));
    assert_eq!(UserKey::under("Software"), Err(RegistryError::BadKey));
    assert_eq!(UserKey::under(r"Software\AtlasEngine").unwrap(), key);
    let child = key.child("Install").unwrap();
    assert_eq!(child.location(), r"HKCU\Software\AtlasEngine\Install");
}

#[test]
fn registry_calls_reject_bad_arguments() {
    for bad in [
        r"HKCU\Software\\AtlasEngine",
        r"HKCU\Software\AtlasEngine\",
        r"HKCU\Software\.",
        r"HKCU\Software\..\AtlasEngine",
        "HKCU\\Software\\Atlas\0Engine",
        "HKCU\\Software\\Atlas\nEngine",
    ] {
        assert_eq!(UserKey::parse(bad), Err(RegistryError::BadKey), "{bad:?}");
    }
    let longest = "k".repeat(MAX_KEY_PART);
    assert!(UserKey::parse(&format!(r"HKCU\Software\{longest}")).is_ok());
    assert_eq!(
        UserKey::parse(&format!(r"HKCU\Software\{longest}k")),
        Err(RegistryError::BadKey)
    );
    // A key of the test's own, removed when dropped, so a call that should have been refused
    // and was not (a mutant, a regression) leaves nothing in the person's registry.
    let own = TestKey::new("refused");
    let key = own.0.clone();
    assert_eq!(key.child(""), Err(RegistryError::BadKey));
    assert_eq!(key.child(r"a\b"), Err(RegistryError::BadKey));
    let text = RegValue::Text("x".to_owned());
    for name in ["a\0b", "a\nb"] {
        assert_eq!(set_value(&key, name, &text), Err(RegistryError::BadName));
        assert_eq!(value(&key, name), Err(RegistryError::BadName));
        assert_eq!(delete_value(&key, name), Err(RegistryError::BadName));
    }
    let long_name = "n".repeat(MAX_VALUE_NAME + 1);
    assert_eq!(
        set_value(&key, &long_name, &text),
        Err(RegistryError::BadName)
    );
    let nul = RegValue::Text("Atlas\0Engine".to_owned());
    assert_eq!(set_value(&key, "a", &nul), Err(RegistryError::BadText));
    let long_text = RegValue::Text("t".repeat(MAX_TEXT + 1));
    assert_eq!(
        set_value(&key, "a", &long_text),
        Err(RegistryError::BadText)
    );
    // Nothing was written by a refused call.
    #[cfg(windows)]
    assert_eq!(value_names(&key), Ok(None));
}

#[cfg(windows)]
#[test]
fn registry_value_round_trips_under_hkcu() {
    let test = TestKey::new("round");
    let key = &test.0;
    assert_eq!(value_names(key), Ok(None), "the key starts absent");
    assert_eq!(value(key, "DisplayName"), Ok(None));
    let name = RegValue::Text("Atlas Engine".to_owned());
    let size = RegValue::Number(0xFFFF_FFFE);
    let accented = RegValue::Text("C:\\Users\\\u{e9}\u{f1}\\Atlas \u{1F600}".to_owned()); // lang-ignore: a path outside ASCII
    assert_eq!(set_value(key, "DisplayName", &name), Ok(()));
    assert_eq!(set_value(key, "EstimatedSize", &size), Ok(()));
    assert_eq!(set_value(key, "InstallLocation", &accented), Ok(()));
    assert_eq!(set_value(key, "", &RegValue::Text(String::new())), Ok(()));
    assert_eq!(value(key, "DisplayName"), Ok(Some(name.clone())));
    assert_eq!(value(key, "EstimatedSize"), Ok(Some(size)));
    assert_eq!(value(key, "InstallLocation"), Ok(Some(accented)));
    assert_eq!(value(key, ""), Ok(Some(RegValue::Text(String::new()))));
    assert_eq!(value(key, "Publisher"), Ok(None));
    assert_eq!(
        value_names(key),
        Ok(Some(vec![
            String::new(),
            "DisplayName".to_owned(),
            "EstimatedSize".to_owned(),
            "InstallLocation".to_owned(),
        ]))
    );
    // A value written again is replaced, with its type.
    assert_eq!(set_value(key, "DisplayName", &RegValue::Number(7)), Ok(()));
    assert_eq!(value(key, "DisplayName"), Ok(Some(RegValue::Number(7))));
    assert_eq!(delete_value(key, "DisplayName"), Ok(true));
    assert_eq!(delete_value(key, "DisplayName"), Ok(false));
    assert_eq!(value(key, "DisplayName"), Ok(None));
    // The longest text reads back whole.
    let longest = RegValue::Text("t".repeat(MAX_TEXT));
    assert_eq!(set_value(key, "Long", &longest), Ok(()));
    assert_eq!(value(key, "Long"), Ok(Some(longest)));
}

#[cfg(windows)]
#[test]
fn registry_tree_delete_leaves_nothing() {
    let test = TestKey::new("tree");
    let key = &test.0;
    let deep = key.child("Sub").unwrap().child("Deeper").unwrap();
    let one = RegValue::Number(1);
    assert_eq!(set_value(key, "Top", &one), Ok(()));
    assert_eq!(set_value(&deep, "Deep", &one), Ok(()));
    assert_eq!(value_names(&deep), Ok(Some(vec!["Deep".to_owned()])));
    assert_eq!(delete_tree(key), Ok(true));
    assert_eq!(value_names(key), Ok(None), "the key itself is gone");
    assert_eq!(value_names(&deep), Ok(None));
    assert_eq!(delete_tree(key), Ok(false), "a second delete finds nothing");
    assert_eq!(delete_value(key, "Top"), Ok(false));
    // The parent `Software` is untouched: a sibling key of the test still reads.
    let sibling = TestKey::new("sibling");
    assert_eq!(set_value(&sibling.0, "Kept", &one), Ok(()));
    assert_eq!(delete_tree(key), Ok(false));
    assert_eq!(value(&sibling.0, "Kept"), Ok(Some(one)));
}

/// The last value gone, its key goes too, but never with something another program put there.
#[cfg(windows)]
#[test]
fn only_an_empty_key_is_removed() {
    let test = TestKey::new("empty");
    let key = test.0.child(".ext").unwrap();
    let sub = key.child("OpenWithProgids").unwrap();
    let one = RegValue::Number(1);
    assert_eq!(delete_empty_key(&key), Ok(false), "not there");
    assert_eq!(set_value(&key, "", &one), Ok(()));
    assert_eq!(delete_empty_key(&key), Ok(false), "it holds a value");
    assert_eq!(value(&key, ""), Ok(Some(one.clone())));
    assert_eq!(delete_value(&key, ""), Ok(true));
    assert_eq!(set_value(&sub, "Other.Class", &one), Ok(()));
    assert_eq!(delete_empty_key(&key), Ok(false), "it holds a subkey");
    assert_eq!(value(&sub, "Other.Class"), Ok(Some(one)));
    assert_eq!(delete_tree(&sub), Ok(true));
    assert_eq!(delete_empty_key(&key), Ok(true));
    assert_eq!(value_names(&key), Ok(None));
}

/// `.exe` is registered for the whole machine on every Windows; a made-up extension is not.
#[test]
fn machine_class_only_reads() {
    for bad in ["exe", "", r".exe\shell", r"..\x", ".a\0b"] {
        assert_eq!(machine_class(bad), Err(RegistryError::BadKey), "{bad:?}");
    }
    #[cfg(windows)]
    {
        assert_eq!(machine_class(".exe"), Ok(Some("exefile".to_owned())));
        assert_eq!(machine_class(".atlas-engine-test"), Ok(None));
    }
}

/// The event only asks Explorer to read its classes again; it changes nothing.
#[test]
fn the_shell_is_told_of_a_change() {
    associations_changed();
}

#[cfg(not(windows))]
#[test]
fn elsewhere_there_is_no_registry() {
    let key = UserKey::parse(r"HKCU\Software\AtlasEngine").unwrap();
    assert_eq!(value_names(&key), Err(RegistryError::Unsupported));
    assert_eq!(delete_tree(&key), Err(RegistryError::Unsupported));
}
