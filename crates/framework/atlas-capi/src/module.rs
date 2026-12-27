//! A module behind its pointers: its description read once, with every pointer checked, and its
//! functions called for a batch.

use std::any::Any;
use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};

use atlas_core::{err, Result};
use atlas_reflect::ColumnMut;
use atlas_script_native::errors::BAD_DESCRIPTION;
use atlas_script_native::{
    same_version, Batch, Column, ComponentSheet, Ended, Entry, Failure, Host, LeafSheet, LeafType,
    Module, ScriptSheet,
};

use crate::floats::module_runs;
use crate::table::{
    text_of, with_frame, AtlasBatch, AtlasFailure, AtlasHostApi, AtlasStr, RawColumn, TABLE,
};

/// A function of a script (`AtlasTick`). It may unwind, so that a panic of a module linked into
/// this program is caught here. That of a library is not: it has a standard library of its own,
/// whose panics are foreign to this one, and one that leaves it ends the program. So a library
/// catches its own (docs/limitations/atlas-capi.md, L-capi-02).
pub type AtlasTick = unsafe extern "C-unwind" fn(*mut AtlasBatch, *mut AtlasFailure) -> i32;

/// The function a module exports (`AtlasModuleEntry`).
pub type AtlasModuleEntry =
    unsafe extern "C-unwind" fn(*const AtlasHostApi, *mut AtlasNativeModuleInfo) -> i32;

/// `AtlasLeaf`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct AtlasLeaf {
    /// Its path in the component.
    pub path: AtlasStr,
    /// The number of its [`LeafType`].
    pub of: u32,
    /// 1 when the column goes back.
    pub write: u32,
}

/// `AtlasComponent`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct AtlasComponent {
    /// Its reflected name.
    pub name: AtlasStr,
    /// Its leaves.
    pub leaves: *const AtlasLeaf,
    /// How many.
    pub leaves_len: u32,
    /// 1 when the script may write it.
    pub write: u32,
}

/// `AtlasScript`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct AtlasScript {
    /// Its bytes.
    pub size: u32,
    /// [`PARALLEL`] or nothing.
    pub flags: u32,
    /// Its file in the project.
    pub file: AtlasStr,
    /// Its components.
    pub components: *const AtlasComponent,
    /// How many.
    pub components_len: u32,
    /// Zero.
    pub reserved: u32,
    /// Its function of the tick.
    pub tick: Option<AtlasTick>,
    /// That of a tick of the pause.
    pub tick_paused: Option<AtlasTick>,
}

/// `ATLAS_SCRIPT_PARALLEL`.
pub const PARALLEL: u32 = 1; // fixed: part of the interface

/// `AtlasNativeModuleInfo`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct AtlasNativeModuleInfo {
    /// Its bytes.
    pub size: u32,
    /// The major version of the interface.
    pub abi_major: u32,
    /// The calls the header of the module knew.
    pub api_level: u32,
    /// How many scripts.
    pub scripts_len: u32,
    /// The scripts.
    pub scripts: *const *const AtlasScript,
}

/// The most scripts, components of a script and leaves of a component that are read: a number
/// above is not one a module means.
const MOST: u32 = 4096; // fixed: far above any project, and it bounds what a wrong number reads

/// The bytes a script may say why it failed in, and those of the file of its line.
const WORDS: usize = 1024; // fixed: a message, not a document

/// A loaded module.
#[derive(Debug)]
pub struct NativeModule {
    scripts: Vec<ScriptSheet>,
    /// The functions of each script: the tick and that of the pause.
    entries: Vec<[Option<AtlasTick>; 2]>,
}

/// What reads the description of the module `library`.
struct Reader<'l> {
    library: &'l str,
}

impl Reader<'_> {
    fn wrong(&self, what: impl std::fmt::Display) -> atlas_core::AtlasError {
        err!(BAD_DESCRIPTION, library = self.library, what = what)
    }

    /// The value at `from`.
    ///
    /// # Safety
    /// A `from` that is not null and is aligned points to a value of `T`.
    #[expect(unsafe_code, reason = "a description is made of pointers (ADR 0040)")]
    unsafe fn at<T: Copy>(&self, from: *const T, what: &str) -> Result<T> {
        if from.is_null() || !from.is_aligned() {
            return Err(self.wrong(format!("{what} is null or not aligned")));
        }
        // SAFETY: not null, aligned, and the caller promises the value; test
        // `a_description_with_a_wrong_pointer_or_number_is_refused`.
        Ok(unsafe { from.read() })
    }

    /// The `count` values from `from`.
    ///
    /// # Safety
    /// As [`at`](Self::at), for each of them.
    #[expect(unsafe_code, reason = "a description is made of pointers (ADR 0040)")]
    unsafe fn list<T: Copy>(&self, from: *const T, count: u32, what: &str) -> Result<Vec<T>> {
        if count > MOST {
            return Err(self.wrong(format!("{what} are {count}, more than {MOST}")));
        }
        let one = |at| {
            // SAFETY: below the count, for which the caller promises values: one that is null is
            // refused at the first, which adds nothing to it. Test
            // `a_description_with_a_wrong_pointer_or_number_is_refused`.
            unsafe { self.at(from.wrapping_add(at), what) }
        };
        (0..count as usize).map(one).collect()
    }

    /// # Safety
    /// As [`text_of`].
    #[expect(unsafe_code, reason = "a description is made of pointers (ADR 0040)")]
    unsafe fn text(&self, text: AtlasStr) -> Result<String> {
        // SAFETY: the promise of the caller; test
        // `a_description_with_a_wrong_pointer_or_number_is_refused`.
        let text = unsafe { text_of(text.text, text.length) };
        text.map(str::to_owned).map_err(|what| self.wrong(what))
    }

    fn flag(&self, number: u32, what: &str) -> Result<bool> {
        match number {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(self.wrong(format!("{what} is {number}, neither 0 nor 1"))),
        }
    }

    /// The script at `from`, and its functions.
    ///
    /// # Safety
    /// As [`at`](Self::at), for the script and all it points to.
    #[expect(unsafe_code, reason = "a description is made of pointers (ADR 0040)")]
    unsafe fn script(
        &self,
        from: *const AtlasScript,
    ) -> Result<(ScriptSheet, [Option<AtlasTick>; 2])> {
        // SAFETY: the promise of the caller. The size is read alone first, so that a script made
        // for a shorter structure is not read past its end. Test
        // `a_description_with_a_wrong_pointer_or_number_is_refused`.
        let size = unsafe { self.at(from.cast::<u32>(), "a script") }?;
        if (size as usize) < size_of::<AtlasScript>() {
            return Err(self.wrong(format!("a script says it has {size} bytes")));
        }
        // SAFETY: as above, and it has the bytes.
        let script = unsafe { self.at(from, "a script") }?;
        if script.flags & !PARALLEL != 0 || script.reserved != 0 {
            return Err(self.wrong("a script has a flag this engine does not know"));
        }
        // SAFETY: the promise of the caller.
        let file = unsafe { self.text(script.file) }?;
        if file.is_empty() {
            return Err(self.wrong("a script has no file"));
        }
        // SAFETY: the promise of the caller.
        let components =
            unsafe { self.list(script.components, script.components_len, "the components") }?;
        let mut sheets = Vec::with_capacity(components.len());
        for component in components {
            // SAFETY: the promise of the caller.
            let (name, leaves) = unsafe {
                (
                    self.text(component.name)?,
                    self.list(component.leaves, component.leaves_len, "the leaves")?,
                )
            };
            let mut read = Vec::with_capacity(leaves.len());
            for leaf in leaves {
                // SAFETY: the promise of the caller.
                let path = unsafe { self.text(leaf.path) }?;
                let of = LeafType::numbered(leaf.of);
                let of = of.ok_or_else(|| {
                    self.wrong(format!("the leaf {path} has the type {}", leaf.of))
                })?;
                read.push(LeafSheet {
                    path,
                    of: of.0.to_owned(),
                    write: self.flag(leaf.write, "the write of a leaf")?,
                });
            }
            sheets.push(ComponentSheet {
                name,
                write: self.flag(component.write, "the write of a component")?,
                leaves: read,
            });
        }
        let sheet = ScriptSheet {
            file,
            parallel: script.flags & PARALLEL != 0,
            tick: script.tick.is_some(),
            tick_paused: script.tick_paused.is_some(),
            components: sheets,
        };
        Ok((sheet, [script.tick, script.tick_paused]))
    }
}

/// The words of a panic.
fn panicked(payload: &(dyn Any + Send)) -> String {
    let words = payload
        .downcast_ref::<&str>()
        .map(|words| (*words).to_owned());
    let words = words.or_else(|| payload.downcast_ref::<String>().cloned());
    format!("it panicked: {}", words.unwrap_or_default())
}

impl NativeModule {
    /// The module whose entry is `entry`, called now with the table of the engine; `library` is
    /// its name in a refusal.
    ///
    /// # Errors
    /// `ATL-CAPI-0001` for a module of another version, `ATL-CAPI-0002` for one that fails or
    /// describes itself wrongly.
    ///
    /// # Safety
    /// `entry` follows atlas.h: what the description points to is there and stays as long as the
    /// program runs, and so do its functions.
    #[expect(
        unsafe_code,
        reason = "a module is reached through its entry (ADR 0040)"
    )]
    pub unsafe fn from_entry(library: &str, entry: AtlasModuleEntry) -> Result<Self> {
        let reader = Reader { library };
        let size = size_of::<AtlasNativeModuleInfo>() as u32;
        let mut info = AtlasNativeModuleInfo {
            size,
            abi_major: 0,
            api_level: 0,
            scripts_len: 0,
            scripts: std::ptr::null(),
        };
        let out = &raw mut info;
        let enters = AssertUnwindSafe(|| {
            // SAFETY: the table never goes and `out` is a description with room; the caller
            // promises that the entry follows atlas.h. Test
            // `the_host_suite_passes_through_the_c_interface`.
            unsafe { entry(&raw const TABLE, out) }
        });
        let called = module_runs(|| catch_unwind(enters));
        let status = called.map_err(|payload| reader.wrong(panicked(&*payload)))?;
        same_version(library, info.abi_major, info.api_level)?;
        if status != 0 {
            return Err(reader.wrong(format!("its entry answers {status}")));
        }
        // The first version has this one size. When the structure grows, a module of today's
        // header is still served: the least stays, and `size` is what there is room for.
        if info.size != size {
            return Err(reader.wrong(format!("it says it has {} bytes", info.size)));
        }
        // SAFETY: the promise of the caller; null, a count past the most and a wrong size are
        // refused. Test `a_description_with_a_wrong_pointer_or_number_is_refused`.
        let scripts = unsafe { reader.list(info.scripts, info.scripts_len, "the scripts") }?;
        let mut module = Self {
            scripts: Vec::with_capacity(scripts.len()),
            entries: Vec::with_capacity(scripts.len()),
        };
        for script in scripts {
            // SAFETY: as above.
            let (sheet, entries) = unsafe { reader.script(script) }?;
            if module.scripts.iter().any(|other| other.file == sheet.file) {
                return Err(reader.wrong(format!("it has the script {} twice", sheet.file)));
            }
            module.scripts.push(sheet);
            module.entries.push(entries);
        }
        Ok(module)
    }
}

/// The column as the module gets it.
fn raw(column: &mut Column) -> RawColumn {
    let (numbers, rows, of): (*mut c_void, _, _) = match column.get_mut() {
        ColumnMut::F64(v) => (v.as_mut_ptr().cast(), v.len(), LeafType::F64),
        ColumnMut::F32(v) => (v.as_mut_ptr().cast(), v.len(), LeafType::F32),
        ColumnMut::I32(v) => (v.as_mut_ptr().cast(), v.len(), LeafType::I32),
        ColumnMut::U32(v) => (v.as_mut_ptr().cast(), v.len(), LeafType::U32),
        ColumnMut::I64(v) => (v.as_mut_ptr().cast(), v.len(), LeafType::I64),
        ColumnMut::U64(v) => (v.as_mut_ptr().cast(), v.len(), LeafType::U64),
        ColumnMut::U8(v) => (v.as_mut_ptr().cast(), v.len(), LeafType::Bool),
    };
    RawColumn { numbers, rows, of }
}

impl Module for NativeModule {
    fn scripts(&self) -> &[ScriptSheet] {
        &self.scripts
    }

    #[expect(unsafe_code, reason = "a function of a module is called (ADR 0040)")]
    fn run(
        &self,
        script: usize,
        entry: Entry,
        batch: &mut Batch<'_>,
        host: &mut dyn Host,
    ) -> Ended {
        let entries = self.entries.get(script).copied().unwrap_or_default();
        let run = match entry {
            Entry::Tick => entries[0],
            Entry::Paused => entries[1],
        };
        let Some(run) = run else {
            return Ended::Broken("it has no such function".to_owned());
        };
        let (mut text, mut file) = ([0_u8; WORDS], [0_u8; WORDS]);
        let held: Vec<RawColumn> = batch.columns.iter_mut().map(raw).collect();
        let columns: Vec<*mut c_void> = held.iter().map(|column| column.numbers).collect();
        let count = host.count().min(batch.entities.len());
        let mut c = AtlasBatch {
            size: size_of::<AtlasBatch>() as u32,
            count: count as u32,
            first: batch.first as u32,
            row: batch.first as u32,
            frame: 0,
            dt: batch.dt,
            entities: batch.entities.as_ptr(),
            columns: columns.as_ptr(),
        };
        let mut failure = AtlasFailure {
            size: size_of::<AtlasFailure>() as u32,
            line: 0,
            text: text.as_mut_ptr(),
            file: file.as_mut_ptr(),
            text_room: WORDS as u32,
            text_length: 0,
            file_room: WORDS as u32,
            file_length: 0,
        };
        let (at, why) = (&raw mut c, &raw mut failure);
        let ended = with_frame(host, &held, at, |frame| {
            let runs = AssertUnwindSafe(|| {
                // SAFETY: `at` and `why` point to locals of this function that nothing else uses
                // while the module runs, but for the call back, which goes through `at` too. The
                // columns are those of the batch, borrowed for as long as this runs, and hold
                // `count` rows each. The function is of a module that follows atlas.h
                // (`from_entry`). Tests `the_host_suite_passes_through_the_c_interface` and
                // `a_panic_in_a_module_is_a_failure_of_its_batch`.
                unsafe {
                    (*at).frame = frame;
                    run(at, why)
                }
            });
            module_runs(|| catch_unwind(runs))
        });
        let row = c.row as usize;
        let message = match ended {
            Ok(0) => return Ended::Well,
            Ok(_) => words(&text, failure.text_length),
            Err(payload) => Some(panicked(&*payload)),
        };
        match (message, words(&file, failure.file_length)) {
            (Some(message), Some(file)) => {
                let line = failure.line;
                let why = Failure {
                    message,
                    file,
                    line,
                };
                Ended::Failed(row, why)
            }
            _ => Ended::Broken("its failure is longer than the room for it".to_owned()),
        }
    }
}

/// The first `length` bytes of `room` as a text; `None` when it does not have so many.
fn words(room: &[u8], length: u32) -> Option<String> {
    let words = room.get(..length as usize)?;
    Some(String::from_utf8_lossy(words).into_owned())
}
