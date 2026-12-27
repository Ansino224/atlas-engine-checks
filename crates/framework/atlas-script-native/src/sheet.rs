//! What a module says of its scripts: for each one its file, its entries, whether its entities
//! may be shared out between threads, and the components it uses with the numbers it wants of
//! them, in the order of its columns.
//!
//! The module gives it to the engine when it loads, and the build writes the same as text beside
//! the library (an `.atl` document), so the Studio reads what a module has without running a line
//! of it. That text is what [`ScriptHost::load`](atlas_script::ScriptHost::load) gets.

use std::collections::BTreeSet;

use atlas_core::{err, Result};
use atlas_format::{parse, Document, Limits};
use atlas_lang::Type;
use atlas_reflect::reflect;
use atlas_script::Bindings;

use crate::errors::{
    ASKED_TWICE, BAD_DESCRIPTION, MODULE_CHANGED, NO_SUCH_LEAF, READ_ONLY_LEAF, WRONG_VERSION,
};
use crate::{ABI_MAJOR, API_LEVEL};

/// The document type of a sheet.
pub const SHEET: &str = "module_sheet"; // fixed: the name in docs/reference/formats.toml
/// The version of its schema.
pub const SHEET_VERSION: u32 = 1; // fixed: raise it with a migration

/// A module and its scripts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sheet {
    /// The library the module is in, as [`NativeLanguage::open`](crate::NativeLanguage::open)
    /// takes it.
    pub library: String,
    /// The major version of the interface it was built for.
    pub abi: u32,
    /// Its scripts.
    pub scripts: Vec<ScriptSheet>,
}
reflect!(Sheet {
    library: String,
    abi: u32,
    scripts: Vec<ScriptSheet>
});

/// One script of a module.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScriptSheet {
    /// Its file in the project (`scripts/mover.cpp`).
    pub file: String,
    /// Its entities share nothing: they may run on several threads.
    pub parallel: bool,
    /// It has `tick`.
    pub tick: bool,
    /// It has `tick_paused`, which runs while the game is paused.
    pub tick_paused: bool,
    /// The components an entity must have; without any the script runs once, for no entity.
    pub components: Vec<ComponentSheet>,
}
reflect!(ScriptSheet {
    file: String,
    parallel: bool,
    tick: bool,
    tick_paused: bool,
    components: Vec<ComponentSheet>
});

/// A component a script uses.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ComponentSheet {
    /// Its reflected name.
    pub name: String,
    /// The script may write it.
    pub write: bool,
    /// The numbers the script wants of it: one column each.
    pub leaves: Vec<LeafSheet>,
}
reflect!(ComponentSheet {
    name: String,
    write: bool,
    leaves: Vec<LeafSheet>
});

/// One number, or yes or no, of a component.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LeafSheet {
    /// Its path inside the component (`translation.x`).
    pub path: String,
    /// What the column holds: one of the names of [`LeafType`].
    pub of: String,
    /// The column goes back into the component.
    pub write: bool,
}
reflect!(LeafSheet {
    path: String,
    of: String,
    write: bool
});

/// What a column holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeafType {
    /// `double`.
    F64,
    /// `float`.
    F32,
    /// `int32_t`.
    I32,
    /// `uint32_t`.
    U32,
    /// `int64_t`.
    I64,
    /// `uint64_t`.
    U64,
    /// One byte, 0 or 1.
    Bool,
}

impl LeafType {
    /// Every type with its name in a sheet; the place of one, from 1, is its number in C.
    pub const ALL: [(&'static str, Self); 7] = [
        ("f64", Self::F64),
        ("f32", Self::F32),
        ("i32", Self::I32),
        ("u32", Self::U32),
        ("i64", Self::I64),
        ("u64", Self::U64),
        ("bool", Self::Bool),
    ]; // fixed: the numbers are part of the interface

    /// The type called `name`.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        let mut all = Self::ALL.iter();
        all.find(|(of, _)| *of == name).map(|(_, ty)| *ty)
    }

    /// The name and the type whose number in C is `number`.
    #[must_use]
    pub fn numbered(number: u32) -> Option<(&'static str, Self)> {
        let place = usize::try_from(number).ok()?.checked_sub(1)?;
        Self::ALL.get(place).copied()
    }

    /// Whether a column of it can hold a field that scripts see as `of`: a real number in either
    /// real, anything else in its own type.
    fn holds(self, of: Type) -> bool {
        match self {
            Self::F64 | Self::F32 => matches!(of, Type::F64 | Type::F32),
            Self::I32 => of == Type::I32,
            Self::U32 => of == Type::U32,
            Self::I64 => of == Type::I64,
            Self::U64 => of == Type::U64,
            Self::Bool => of == Type::Bool,
        }
    }
}

impl Sheet {
    /// The sheet as text.
    ///
    /// # Errors
    /// What [`to_text`](atlas_format::to_text) refuses (nothing a sheet can hold).
    pub fn to_text(&self) -> Result<String> {
        atlas_format::to_text(&Document::of(SHEET, SHEET_VERSION, self))
    }

    /// The sheet the `text` of `file` is.
    ///
    /// # Errors
    /// What the format refuses, at its place in the text; `ATL-CAPI-0001` for a module of another
    /// major version of the interface.
    pub fn read(file: &str, text: &str) -> Result<Self> {
        let document = parse(file, text, &Limits::default())?;
        if document.header.doc_type != SHEET {
            let what = format!("its description `{file}` is a {}", document.header.doc_type);
            return Err(err!(BAD_DESCRIPTION, library = file, what = what));
        }
        document.expect_version(file, SHEET_VERSION)?;
        let mut sheet = Self::default();
        document.read_into(file, &mut sheet)?;
        same_version(&sheet.library, sheet.abi, 0)?;
        Ok(sheet)
    }
}

/// Refuses a module of another major version of the interface, and one whose header knows more
/// calls (`level`) than this engine has.
///
/// # Errors
/// `ATL-CAPI-0001`.
pub fn same_version(library: &str, abi: u32, level: u32) -> Result<()> {
    if abi == ABI_MAJOR && level <= API_LEVEL {
        return Ok(());
    }
    Err(err!(
        WRONG_VERSION,
        library = library,
        module = format!("{abi}.{level}"),
        engine = format!("{ABI_MAJOR}.{API_LEVEL}")
    ))
}

impl ScriptSheet {
    /// Its columns in order: the place of the component, and the leaf.
    pub fn columns(&self) -> impl Iterator<Item = (usize, &LeafSheet)> {
        let components = self.components.iter().enumerate();
        components.flat_map(|(place, component)| component.leaves.iter().map(move |l| (place, l)))
    }

    /// Checks what the script asks for against the components scripts may name.
    ///
    /// # Errors
    /// `ATL-CAPI-0004` for a component or a leaf there is not, or of another type;
    /// `ATL-CAPI-0005` for a leaf written in a component that is only read; `ATL-CAPI-0015` for
    /// a component or a leaf asked for twice; `ATL-CAPI-0003` for a script without an entry.
    pub fn check(&self, bindings: &Bindings) -> Result<Vec<LeafType>> {
        if !self.tick && !self.tick_paused {
            let what = "it has neither tick nor tick_paused";
            return Err(err!(MODULE_CHANGED, script = self.file, what = what));
        }
        let mut types = Vec::new();
        let twice = |what: String| err!(ASKED_TWICE, script = self.file, what = what);
        let mut components = BTreeSet::new();
        for component in &self.components {
            if !components.insert(&component.name) {
                return Err(twice(format!("`{}`", component.name)));
            }
            let missing = |path: &str, of: &str| {
                let name = &component.name;
                err!(
                    NO_SUCH_LEAF,
                    script = self.file,
                    component = name,
                    path = path,
                    of = of
                )
            };
            let bound = bindings.component(&component.name);
            let bound = bound.ok_or_else(|| missing("", "component"))?;
            let mut paths = BTreeSet::new();
            for leaf in &component.leaves {
                if !paths.insert(&leaf.path) {
                    return Err(twice(format!("`{}.{}`", component.name, leaf.path)));
                }
                let field = bound.field(&leaf.path);
                let of = LeafType::named(&leaf.of)
                    .filter(|of| field.is_some_and(|field| of.holds(field.ty)));
                types.push(of.ok_or_else(|| missing(&leaf.path, &leaf.of))?);
                if leaf.write && !component.write {
                    let (component, path) = (&component.name, &leaf.path);
                    return Err(err!(
                        READ_ONLY_LEAF,
                        script = self.file,
                        component = component,
                        path = path
                    ));
                }
            }
        }
        Ok(types)
    }
}

#[cfg(test)]
mod tests {
    use atlas_script::Bindings;

    use super::{same_version, ComponentSheet, LeafSheet, LeafType, ScriptSheet, Sheet};
    use crate::{ABI_MAJOR, API_LEVEL};

    fn scripts() -> Sheet {
        let leaf = |path: &str, of: &str, write| LeafSheet {
            path: path.to_owned(),
            of: of.to_owned(),
            write,
        };
        let component = |name: &str, write, leaves| ComponentSheet {
            name: name.to_owned(),
            write,
            leaves,
        };
        let place = vec![
            leaf("translation.x", "f64", true),
            leaf("translation.y", "f32", false),
        ];
        Sheet {
            library: "build/scripts.dll".to_owned(),
            abi: ABI_MAJOR,
            scripts: vec![
                ScriptSheet {
                    file: "scripts/mover.cpp".to_owned(),
                    parallel: true,
                    tick: true,
                    tick_paused: false,
                    components: vec![
                        component("LocalTransform", true, place),
                        component("Mover", false, vec![leaf("speed", "f64", false)]),
                    ],
                },
                ScriptSheet {
                    file: "scripts/clock.cpp".to_owned(),
                    tick_paused: true,
                    ..ScriptSheet::default()
                },
            ],
        }
    }

    #[test]
    fn old_module_sheet_fixtures_load() {
        let text = include_str!("../tests/fixtures/formats/module_sheet/v1/scripts.atl");
        assert_eq!(Sheet::read("scripts.atl", text).unwrap(), scripts());
    }

    #[test]
    fn a_sheet_reads_back_and_a_wrong_one_is_refused() {
        let text = scripts().to_text().unwrap();
        assert_eq!(Sheet::read("a", &text).unwrap(), scripts());
        let refused = |text: &str| Sheet::read("a", text).unwrap_err().to_string();
        assert!(refused("").starts_with("ATL-FORMAT"));
        assert!(refused("//! atlas scene 1\n{}\n").starts_with("ATL-CAPI-0002"));
        assert!(refused("//! atlas module_sheet 2\n{}\n").starts_with("ATL-FORMAT-0007"));
        assert!(refused("//! atlas module_sheet 1\n{ abi: 2 }\n").starts_with("ATL-CAPI-0001"));
        assert!(Sheet::read("a", "//! atlas module_sheet 1\n{ abi: 1, scripts: 3 }\n").is_err());
        // Every cut of it is a refusal and never a panic.
        for end in 0..text.len() {
            if text.is_char_boundary(end) && end + 2 < text.len() {
                assert!(Sheet::read("a", &text[..end]).is_err(), "{end}");
            }
        }
        assert!(same_version("a", ABI_MAJOR, API_LEVEL).is_ok());
        assert!(same_version("a", ABI_MAJOR, API_LEVEL + 1).is_err());
        assert!(same_version("a", ABI_MAJOR + 1, 0).is_err());
    }

    #[test]
    fn a_type_has_its_name_and_its_number() {
        for (at, (name, of)) in LeafType::ALL.iter().enumerate() {
            assert_eq!(LeafType::named(name), Some(*of));
            let number = u32::try_from(at + 1).unwrap();
            assert_eq!(LeafType::numbered(number), Some((*name, *of)));
        }
        assert_eq!((LeafType::named("i8"), LeafType::numbered(0)), (None, None));
        assert_eq!(LeafType::numbered(8), None);
        // A script without an entry is no script.
        let none = ScriptSheet::default().check(&Bindings::default());
        assert!(none.unwrap_err().to_string().starts_with("ATL-CAPI-0003"));
    }
}
