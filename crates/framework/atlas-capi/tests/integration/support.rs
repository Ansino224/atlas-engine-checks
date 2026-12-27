//! A module written in Rust with the types of atlas.h, as one in C is: its description is made of
//! pointers and its functions reach the engine through the table only.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::sync::Arc;

use atlas_capi::{
    AtlasBatch, AtlasComponent, AtlasFailure, AtlasHostApi, AtlasLeaf, AtlasNativeModuleInfo,
    AtlasScript, AtlasStr, AtlasTick, AtlasValue, NativeModule, PARALLEL, TABLE, TAG_NONE,
    TAG_NUMBER, TAG_TEXT, TAG_WHOLE, TAG_YES_NO,
};
use atlas_core::Result;
use atlas_ecs::{Entity, JobSystem, World};
use atlas_reflect::{reflect, TypeRegistry};
use atlas_script::{
    load_as, ActionState, Bindings, Budgets, EntitySinks, Frame, Language, ScriptFailure,
    ScriptHost,
};
use atlas_script_native::{LeafType, Module, NativeLanguage, NativeSystem, Sheet, ABI_MAJOR};

/// A component with a number of several kinds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spot {
    pub x: f64,
    pub small: f32,
    pub count: i32,
    pub on: bool,
}
reflect!(Spot {
    x: f64,
    small: f32,
    count: i32,
    on: bool
});

/// A component the scripts only read.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Speed {
    pub x: f64,
}
reflect!(Speed { x: f64 });

pub fn types() -> TypeRegistry {
    let mut types = TypeRegistry::new();
    types.register_component::<Spot>().unwrap();
    types.register_component::<Speed>().unwrap();
    types
}

pub fn str_of(text: &str) -> AtlasStr {
    AtlasStr {
        text: text.as_ptr(),
        length: text.len() as u64,
    }
}

fn leak<T: 'static>(list: Vec<T>) -> (*const T, u32) {
    let list: &'static [T] = Box::leak(list.into_boxed_slice());
    (list.as_ptr(), u32::try_from(list.len()).unwrap())
}

/// The number of a type in C.
pub fn number(of: LeafType) -> u32 {
    let place = LeafType::ALL.iter().position(|(_, ty)| *ty == of);
    u32::try_from(place.unwrap() + 1).unwrap()
}

/// A leaf of a script: its path, its type and whether it goes back.
pub type Leaf = (&'static str, LeafType, bool);

/// A component as C describes it.
pub fn component(name: &'static str, write: bool, leaves: &[Leaf]) -> AtlasComponent {
    let leaf = |(path, of, write): &Leaf| AtlasLeaf {
        path: str_of(path),
        of: number(*of),
        write: u32::from(*write),
    };
    let (leaves, leaves_len) = leak(leaves.iter().map(leaf).collect());
    AtlasComponent {
        name: str_of(name),
        leaves,
        leaves_len,
        write: u32::from(write),
    }
}

/// A script as C describes it, on one thread.
pub fn script(file: &'static str, components: Vec<AtlasComponent>, tick: AtlasTick) -> AtlasScript {
    let (components, components_len) = leak(components);
    AtlasScript {
        size: size_of::<AtlasScript>() as u32,
        flags: 0,
        file: str_of(file),
        components,
        components_len,
        reserved: 0,
        tick: Some(tick),
        tick_paused: None,
    }
}

/// The same script, whose entities share nothing.
pub fn parallel(script: AtlasScript) -> AtlasScript {
    AtlasScript {
        flags: PARALLEL,
        ..script
    }
}

/// The description of these scripts.
pub fn description(scripts: Vec<AtlasScript>) -> AtlasNativeModuleInfo {
    let one = |script| std::ptr::from_ref(Box::leak(Box::new(script)));
    let (scripts, scripts_len) = leak(scripts.into_iter().map(one).collect());
    AtlasNativeModuleInfo {
        size: size_of::<AtlasNativeModuleInfo>() as u32,
        abi_major: ABI_MAJOR,
        api_level: TABLE.api_level,
        scripts_len,
        scripts,
    }
}

/// A structure of atlas.h: its name, its bytes, and where each field is.
pub type Layout = (&'static str, usize, Vec<(&'static str, usize)>);

/// Every structure that crosses the border, as Rust lays it out. Two fields have another name in
/// C, where `type` is no word of the language and a union has a name.
pub fn layouts() -> Vec<Layout> {
    macro_rules! layout {
        ($of:ident { $($field:ident)* }) => {
            (
                stringify!($of),
                size_of::<$of>(),
                vec![$((c_name(stringify!($field)), std::mem::offset_of!($of, $field))),*],
            )
        };
    }
    fn c_name(field: &'static str) -> &'static str {
        match field {
            "of" => "type",
            "bits" => "as",
            other => other,
        }
    }
    vec![
        layout!(AtlasStr { text length }),
        layout!(AtlasValue { tag length bits }),
        layout!(AtlasHostApi { size abi_major api_level reserved find_call call last_error }),
        layout!(AtlasBatch { size count first row frame dt entities columns }),
        layout!(AtlasFailure {
            size line text file text_room text_length file_room file_length
        }),
        layout!(AtlasLeaf { path of write }),
        layout!(AtlasComponent { name leaves leaves_len write }),
        layout!(AtlasScript {
            size flags file components components_len reserved tick tick_paused
        }),
        layout!(AtlasNativeModuleInfo { size abi_major api_level scripts_len scripts }),
    ]
}

thread_local! {
    /// What [`entry`] answers on this thread.
    static NEXT: Cell<Option<(AtlasNativeModuleInfo, i32)>> = const { Cell::new(None) };
    /// What [`Here`] opens on this thread.
    static OPEN: RefCell<BTreeMap<String, Arc<NativeModule>>> = const { RefCell::new(BTreeMap::new()) };
}

#[expect(unsafe_code, reason = "a module is given pointers")]
unsafe extern "C-unwind" fn entry(
    api: *const AtlasHostApi,
    out: *mut AtlasNativeModuleInfo,
) -> i32 {
    // SAFETY: the engine gives its table and room for a description.
    unsafe {
        assert_eq!((*api).size as usize, size_of::<AtlasHostApi>());
        assert_eq!((*out).size as usize, size_of::<AtlasNativeModuleInfo>());
        let Some((info, status)) = NEXT.take() else {
            panic!("no description")
        };
        out.write(info);
        status
    }
}

/// The module that gives this description and this status.
#[expect(unsafe_code, reason = "the entry of a module is unsafe to call")]
pub fn load(info: AtlasNativeModuleInfo, status: i32) -> Result<NativeModule> {
    NEXT.set(Some((info, status)));
    // SAFETY: the description points to what is never freed, or to null and to what the engine
    // refuses before it follows it.
    unsafe { NativeModule::from_entry("here", entry) }
}

/// The language of these modules.
#[derive(Debug)]
pub struct Here;

pub static HERE: Language = Language {
    name: "native",
    extension: "native",
    version: "1",
    sandboxed: false,
    deterministic: false,
    load: load_as::<NativeSystem<Here>>,
};

impl NativeLanguage for Here {
    fn language() -> &'static Language {
        &HERE
    }

    fn open(library: &str) -> Result<Arc<dyn Module>> {
        let open = OPEN.with_borrow(|open| open.get(library).cloned());
        Ok(open.unwrap_or_else(|| panic!("{library} is not open")))
    }
}

/// Has [`Here`] open `module` as `library`; its sheet.
pub fn give(library: &str, module: NativeModule) -> Sheet {
    let sheet = Sheet {
        library: library.to_owned(),
        abi: ABI_MAJOR,
        scripts: module.scripts().to_vec(),
    };
    OPEN.with_borrow_mut(|open| open.insert(library.to_owned(), Arc::new(module)));
    sheet
}

/// The first script of `scripts`, loaded from the text of its sheet.
pub fn system(scripts: Vec<AtlasScript>) -> NativeSystem<Here> {
    loaded(scripts).unwrap()
}

/// The same, or why it is refused.
pub fn loaded(scripts: Vec<AtlasScript>) -> Result<NativeSystem<Here>> {
    let sheet = give("here", load(description(scripts), 0).unwrap());
    let (file, text) = (sheet.scripts[0].file.clone(), sheet.to_text().unwrap());
    let bindings = Bindings::from_registry(&types());
    ScriptHost::load(&file, &text, &bindings, &Budgets::default())
}

/// The tick of `dt` with these actions.
pub fn frame(actions: &(dyn Fn(&str) -> ActionState + Sync)) -> Frame<'_> {
    Frame {
        dt: 0.1,
        actions,
        screens: None,
        sounds: None,
        saves: None,
    }
}

/// One tick of `system` on `threads` threads.
pub fn tick(
    system: &mut dyn ScriptHost,
    threads: usize,
    world: &mut World,
    sinks: EntitySinks<'_>,
) -> Vec<ScriptFailure> {
    let jobs = JobSystem::new(threads).unwrap();
    let held = |name: &str| ActionState {
        down: name == "jump",
        ..ActionState::default()
    };
    let failures = system.run_tick(&jobs, world, &types(), &frame(&held), sinks);
    world.advance_tick();
    failures
}

/// The code and the entity of each failure.
pub fn codes(failures: &[ScriptFailure]) -> Vec<(Option<Entity>, String)> {
    let one = |f: &ScriptFailure| (f.entity, f.error.to_diagnostic().code.to_string());
    failures.iter().map(one).collect()
}

/// The row a body runs for.
#[derive(Clone, Copy)]
pub struct Row {
    pub batch: *mut AtlasBatch,
    pub at: usize,
}

/// Why a body failed: its words, or none for the call that was refused; and its line.
pub type Fails = std::result::Result<(), (String, u32)>;

#[expect(unsafe_code, reason = "a module works on pointers, as one in C does")]
impl Row {
    pub fn get<T: Copy>(self, column: usize) -> T {
        // SAFETY: the columns of the description, in its order and of its types.
        unsafe {
            *(*(*self.batch).columns.add(column))
                .cast::<T>()
                .add(self.at)
        }
    }

    pub fn set<T>(self, column: usize, value: T) {
        // SAFETY: as `get`.
        unsafe {
            *(*(*self.batch).columns.add(column))
                .cast::<T>()
                .add(self.at) = value;
        };
    }

    pub fn entity(self) -> i64 {
        // SAFETY: an entity for each row.
        unsafe { *(*self.batch).entities.add(self.at) }
    }

    pub fn dt(self) -> f64 {
        // SAFETY: the batch the engine gave.
        unsafe { (*self.batch).dt }
    }

    /// Makes the call `name` of this shape.
    pub fn call(self, name: &str, shape: &str, args: &[AtlasValue]) -> Result<AtlasValue, i32> {
        // SAFETY: the frame of the batch that runs.
        let frame = unsafe { (*self.batch).frame };
        call(frame, self.at as u32, name, shape, args)
    }
}

pub fn value(tag: u32, bits: u64) -> AtlasValue {
    AtlasValue {
        tag,
        length: 0,
        bits,
    }
}

pub fn text(text: &str) -> AtlasValue {
    AtlasValue {
        tag: TAG_TEXT,
        length: text.len() as u32,
        bits: text.as_ptr().expose_provenance() as u64,
    }
}

pub fn real(number: f64) -> AtlasValue {
    value(TAG_NUMBER, number.to_bits())
}

pub fn whole(number: i64) -> AtlasValue {
    value(TAG_WHOLE, number.cast_unsigned())
}

pub fn yes(flag: bool) -> AtlasValue {
    value(TAG_YES_NO, u64::from(flag))
}

/// Makes a call through the table, as C does.
#[expect(unsafe_code, reason = "a module calls through pointers")]
pub fn call(
    frame: u64,
    row: u32,
    name: &str,
    shape: &str,
    args: &[AtlasValue],
) -> Result<AtlasValue, i32> {
    let mut answer = value(TAG_NONE, 0);
    // SAFETY: texts, arguments and room that live through the calls.
    let status = unsafe {
        let id = (TABLE.find_call)(str_of(name), str_of(shape));
        let count = args.len() as u32;
        (TABLE.call)(frame, row, id, args.as_ptr(), count, &raw mut answer, 1)
    };
    if status == 0 {
        Ok(answer)
    } else {
        Err(status)
    }
}

/// The words of the newest refusal on this thread.
#[expect(unsafe_code, reason = "a module calls through pointers")]
pub fn last_error() -> String {
    let (mut room, mut needed) = (vec![0_u8; 4096], 0);
    // SAFETY: room for the bytes it says, and a number.
    let status = unsafe { (TABLE.last_error)(room.as_mut_ptr(), 4096, &raw mut needed) };
    assert_eq!(status, 0);
    room.truncate(needed as usize);
    String::from_utf8(room).unwrap()
}

/// The loop of a script around `body`, as the header of a language writes it.
#[expect(unsafe_code, reason = "a module works on pointers, as one in C does")]
pub fn each(
    batch: *mut AtlasBatch,
    failure: *mut AtlasFailure,
    body: impl Fn(Row) -> Fails,
) -> i32 {
    // SAFETY: the batch and the failure the engine gives, used by this thread alone.
    unsafe {
        let mut at = (*batch).first;
        while at < (*batch).count {
            (*batch).row = at;
            let row = Row {
                batch,
                at: at as usize,
            };
            if let Err((words, line)) = body(row) {
                assert!(words.len() <= (*failure).text_room as usize);
                std::ptr::copy_nonoverlapping(words.as_ptr(), (*failure).text, words.len());
                (*failure).text_length = words.len() as u32;
                (*failure).line = line;
                return -1;
            }
            at += 1;
        }
    }
    0
}

/// A function of a script from its body.
#[macro_export]
macro_rules! script {
    ($name:ident, |$row:ident| $body:expr) => {
        #[expect(unsafe_code, reason = "a function of a module is given pointers")]
        unsafe extern "C-unwind" fn $name(
            batch: *mut atlas_capi::AtlasBatch,
            failure: *mut atlas_capi::AtlasFailure,
        ) -> i32 {
            $crate::support::each(batch, failure, |$row| $body)
        }
    };
}
