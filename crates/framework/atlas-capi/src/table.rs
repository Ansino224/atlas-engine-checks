//! The shapes of `atlas.h` in Rust, and the table of three functions the engine gives to a
//! module.
//!
//! A module calls back with a frame: a number that is good on one thread while one call of the
//! module runs. The shell keeps, for each thread, the frame that is open there; a number that is
//! not that one is refused, so nothing a module keeps is ever followed.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::marker::PhantomData;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicU32, Ordering};

use atlas_core::{err, AtlasError, Result};
use atlas_reflect::ColumnRef;
use atlas_script_native::errors::{BAD_CALL, FRAME_ENDED, OTHER_THREAD};
use atlas_script_native::{find_call, Columns, Given, Host, LeafType, Status, ABI_MAJOR};

use crate::floats::engine_runs;

/// `AtlasStr`.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct AtlasStr {
    /// Its bytes; may be null when there are none.
    pub text: *const u8,
    /// How many.
    pub length: u64,
}

/// `AtlasValue`: `bits` is the union, read by the tag.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
pub struct AtlasValue {
    /// One of the `TAG_` numbers.
    pub tag: u32,
    /// The bytes of a text.
    pub length: u32,
    /// The bits of the number, or the address of the text.
    pub bits: u64,
}

/// `ATLAS_NONE`.
pub const TAG_NONE: u32 = 0; // fixed: part of the interface
/// `ATLAS_NUMBER`.
pub const TAG_NUMBER: u32 = 1; // fixed: part of the interface
/// `ATLAS_WHOLE`.
pub const TAG_WHOLE: u32 = 2; // fixed: part of the interface
/// `ATLAS_YES_NO`.
pub const TAG_YES_NO: u32 = 3; // fixed: part of the interface
/// `ATLAS_TEXT`.
pub const TAG_TEXT: u32 = 4; // fixed: part of the interface
/// `ATLAS_HANDLE`.
pub const TAG_HANDLE: u32 = 5; // fixed: part of the interface

/// The longest text a module may give, in bytes.
pub const MAX_TEXT: u64 = 1 << 20; // fixed: a megabyte, the longest text of a document of the engine

/// The most arguments of a call.
pub(crate) const MAX_ARGS: usize = 16; // fixed: above every row of the table, which a test holds it to

/// The arguments most calls have at most.
const FEW_ARGS: usize = 4; // fixed: a name and a point

/// `AtlasHostApi`.
#[derive(Debug)]
#[repr(C)]
pub struct AtlasHostApi {
    /// Its bytes.
    pub size: u32,
    /// The major version of the interface.
    pub abi_major: u32,
    /// How many calls the engine has.
    pub api_level: u32,
    /// Zero.
    pub reserved: u32,
    /// The number of a call by its name and shape.
    pub find_call: unsafe extern "C" fn(AtlasStr, AtlasStr) -> u32,
    /// Makes a call.
    pub call:
        unsafe extern "C" fn(u64, u32, u32, *const AtlasValue, u32, *mut AtlasValue, u32) -> i32,
    /// Copies the words of the newest refusal.
    pub last_error: unsafe extern "C" fn(*mut u8, u32, *mut u32) -> i32,
}

/// `AtlasBatch`.
#[derive(Debug)]
#[repr(C)]
pub struct AtlasBatch {
    /// Its bytes.
    pub size: u32,
    /// The rows; a call may lower it.
    pub count: u32,
    /// The row to begin at.
    pub first: u32,
    /// The row that runs, which the module writes.
    pub row: u32,
    /// The frame of the calls.
    pub frame: u64,
    /// Seconds since the script last ran.
    pub dt: f64,
    /// The entity of each row.
    pub entities: *const i64,
    /// The columns.
    pub columns: *const *mut c_void,
}

/// `AtlasFailure`.
#[derive(Debug)]
#[repr(C)]
pub struct AtlasFailure {
    /// Its bytes.
    pub size: u32,
    /// The line, from 1.
    pub line: u32,
    /// Room for the words.
    pub text: *mut u8,
    /// Room for the file of the line.
    pub file: *mut u8,
    /// The bytes `text` has room for.
    pub text_room: u32,
    /// Those written.
    pub text_length: u32,
    /// The bytes `file` has room for.
    pub file_room: u32,
    /// Those written.
    pub file_length: u32,
}

/// The table every module gets.
pub static TABLE: AtlasHostApi = AtlasHostApi {
    size: size_of::<AtlasHostApi>() as u32,
    abi_major: ABI_MAJOR,
    api_level: atlas_script_native::API_LEVEL,
    reserved: 0,
    find_call: find,
    call,
    last_error,
}; // fixed: nothing writes it

/// A column of a batch as a module holds it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RawColumn {
    pub(crate) numbers: *mut c_void,
    pub(crate) rows: usize,
    pub(crate) of: LeafType,
}

/// What a call back needs of the batch that runs.
struct Open<'h> {
    host: &'h mut dyn Host,
    held: &'h [RawColumn],
    batch: *mut AtlasBatch,
}

/// The number of a thread is above, the count of its frames below.
const FRAME_BITS: u32 = 40; // fixed: a million million frames of a thread, and 16 million threads

thread_local! {
    static THREAD: Thread = Thread::new();
}

/// The frame that is open on this thread and the words of its newest refusal.
struct Thread {
    number: u64,
    /// The newest frame there was: no number is given twice.
    newest: Cell<u64>,
    /// The frame that is open and where its [`Open`] is; null for none.
    frame: Cell<u64>,
    open: Cell<*mut c_void>,
    error: RefCell<String>,
}

impl Thread {
    fn new() -> Self {
        /// Threads are told apart by the order in which they came.
        static THREADS: AtomicU32 = AtomicU32::new(1);
        let number = u64::from(THREADS.fetch_add(1, Ordering::Relaxed));
        Self {
            number: number << FRAME_BITS,
            newest: Cell::new(0),
            frame: Cell::new(number << FRAME_BITS),
            open: Cell::new(std::ptr::null_mut()),
            error: RefCell::new(String::new()),
        }
    }
}

/// A frame while a module runs with it: closed when this goes.
pub(crate) struct Frame<'o> {
    /// The frame the thread had open before, and where its [`Open`] is.
    before: (u64, *mut c_void),
    of: PhantomData<&'o mut ()>,
}

impl Drop for Frame<'_> {
    fn drop(&mut self) {
        let _ = THREAD.try_with(|thread| {
            thread.frame.set(self.before.0);
            thread.open.set(self.before.1);
        });
    }
}

/// Runs `body` with the number of a new frame of this thread, whose calls go to `host`.
pub(crate) fn with_frame<R>(
    host: &mut dyn Host,
    held: &[RawColumn],
    batch: *mut AtlasBatch,
    body: impl FnOnce(u64) -> R,
) -> R {
    let mut open = Open { host, held, batch };
    let (number, frame) = THREAD.with(|thread| {
        let next = (thread.newest.get() + 1) & ((1 << FRAME_BITS) - 1);
        thread.newest.set(next);
        let number = thread.number | next;
        let open = thread.open.replace((&raw mut open).cast());
        let before = (thread.frame.replace(number), open);
        let of = PhantomData;
        (number, Frame { before, of })
    });
    let result = body(number);
    drop(frame);
    result
}

/// Runs a function of the table: no panic leaves it, and its refusal is kept for `last_error`.
fn guarded(body: impl FnOnce() -> Result<()>) -> i32 {
    let (status, words) = match catch_unwind(AssertUnwindSafe(body)) {
        Ok(Ok(())) => return Status::Ok as i32,
        Ok(Err(error)) => (Status::of(&error), error.to_string()),
        Err(_) => (Status::Panic, "the engine panicked in this call".to_owned()),
    };
    let _ = THREAD.try_with(|thread| thread.error.replace(words));
    status as i32
}

/// The refusal of what a module gave to a function of the table.
fn wrong(call: &str, what: &str) -> AtlasError {
    err!(BAD_CALL, call = call, what = what)
}

/// The text a module gives as `text` and `length`.
///
/// # Safety
/// A `text` that is not null points to `length` bytes that nothing writes while `'t` lasts.
#[expect(unsafe_code, reason = "a text of a module is a pointer (ADR 0040)")]
pub(crate) unsafe fn text_of<'t>(
    text: *const u8,
    length: u64,
) -> std::result::Result<&'t str, &'static str> {
    if length == 0 {
        return Ok("");
    }
    if text.is_null() {
        return Err("a text is null and has a length");
    }
    if length > MAX_TEXT {
        return Err("a text is longer than a megabyte");
    }
    // SAFETY: not null, at most a megabyte, and the caller promises its bytes; test
    // `a_null_and_a_wrong_length_are_coded_errors`.
    let bytes = unsafe { std::slice::from_raw_parts(text, length as usize) };
    std::str::from_utf8(bytes).map_err(|_| "a text is not UTF-8")
}

/// `find_call` of the table.
#[expect(
    unsafe_code,
    reason = "the module gives the texts as pointers (ADR 0040)"
)]
unsafe extern "C" fn find(name: AtlasStr, shape: AtlasStr) -> u32 {
    let mut number = 0;
    guarded(|| {
        // SAFETY: the contract of `find_call` in atlas.h: each text has `length` bytes that stay
        // while this runs; null and too long are refused. Test
        // `a_null_and_a_wrong_length_are_coded_errors`.
        let texts = unsafe {
            (
                text_of(name.text, name.length),
                text_of(shape.text, shape.length),
            )
        };
        let refused = |what| wrong("find_call", what);
        let name = texts.0.map_err(refused)?;
        number = find_call(name, texts.1.map_err(refused)?);
        Ok(())
    });
    number
}

/// The columns of a batch, read while the module waits for a call.
struct Held<'c>(&'c [RawColumn]);

impl Columns for Held<'_> {
    #[expect(
        unsafe_code,
        reason = "the columns a module holds are pointers (ADR 0040)"
    )]
    fn column(&self, at: usize) -> Option<ColumnRef<'_>> {
        let RawColumn { numbers, rows, of } = *self.0.get(at)?;
        macro_rules! numbers {
            ($column:ident, $t:ty) => {
                // SAFETY: the pointer and the count are those of a column of the batch this
                // thread runs (`NativeModule::run`), of this type, which lives until the frame
                // is closed. The module does not write now: it waits for the call this is part
                // of. Every byte pattern is a value of these types. Test
                // `a_single_call_ends_its_batch_after_its_row`.
                ColumnRef::$column(unsafe {
                    std::slice::from_raw_parts(numbers.cast::<$t>().cast_const(), rows)
                })
            };
        }
        Some(match of {
            LeafType::F64 => numbers!(F64, f64),
            LeafType::F32 => numbers!(F32, f32),
            LeafType::I32 => numbers!(I32, i32),
            LeafType::U32 => numbers!(U32, u32),
            LeafType::I64 => numbers!(I64, i64),
            LeafType::U64 => numbers!(U64, u64),
            LeafType::Bool => numbers!(U8, u8),
        })
    }
}

/// The argument a module gives as `value`.
///
/// # Safety
/// As [`text_of`] for a text.
#[expect(unsafe_code, reason = "a text of a module is a pointer (ADR 0040)")]
unsafe fn given<'t>(value: AtlasValue) -> std::result::Result<Given<'t>, &'static str> {
    Ok(match value.tag {
        TAG_NUMBER => Given::Number(f64::from_bits(value.bits)),
        TAG_WHOLE => Given::Whole(value.bits.cast_signed()),
        TAG_YES_NO if value.bits <= 1 => Given::YesNo(value.bits == 1),
        TAG_YES_NO => return Err("a yes or no is neither 0 nor 1"),
        TAG_HANDLE => Given::Handle(value.bits),
        TAG_TEXT => {
            let text = std::ptr::with_exposed_provenance(value.bits as usize);
            // SAFETY: the caller's promise is that of `text_of`; test
            // `a_null_and_a_wrong_length_are_coded_errors`.
            Given::Text(unsafe { text_of(text, u64::from(value.length)) }?)
        }
        _ => return Err("an argument has no kind the engine knows"),
    })
}

/// The arguments a module gives as `args` and `count`, in `room`.
///
/// # Safety
/// An `args` that is not null points to `count` values, whose texts are as in [`text_of`].
#[expect(unsafe_code, reason = "the arguments are a pointer (ADR 0040)")]
unsafe fn given_all<'r, 't>(
    args: *const AtlasValue,
    count: usize,
    room: &'r mut [Given<'t>],
) -> Result<&'r [Given<'t>]> {
    let refused = |what| wrong("call", what);
    let room = room.get_mut(..count);
    let room = room.ok_or_else(|| refused("it has more arguments than any call"))?;
    if count > 0 && (args.is_null() || !args.is_aligned()) {
        return Err(refused("the arguments are null or not aligned"));
    }
    for (at, slot) in room.iter_mut().enumerate() {
        // SAFETY: not null and aligned, and the caller promises `count` values, 16 at most. Test
        // `a_null_and_a_wrong_length_are_coded_errors`.
        let value = unsafe { given(args.add(at).read()) };
        *slot = value.map_err(refused)?;
    }
    Ok(room)
}

/// An answer as the module gets it.
fn answered(answer: Option<Given<'_>>) -> AtlasValue {
    let of = |tag, bits| AtlasValue {
        tag,
        length: 0,
        bits,
    };
    match answer {
        None => of(TAG_NONE, 0),
        Some(Given::Number(number)) => of(TAG_NUMBER, number.to_bits()),
        Some(Given::Whole(whole)) => of(TAG_WHOLE, whole.cast_unsigned()),
        Some(Given::YesNo(flag)) => of(TAG_YES_NO, u64::from(flag)),
        Some(Given::Handle(handle)) => of(TAG_HANDLE, handle),
        Some(Given::Text(text)) => AtlasValue {
            tag: TAG_TEXT,
            length: u32::try_from(text.len()).unwrap_or(u32::MAX),
            bits: text.as_ptr().expose_provenance() as u64,
        },
    }
}

/// `call` of the table.
#[expect(unsafe_code, reason = "a module calls it with pointers (ADR 0040)")]
unsafe extern "C" fn call(
    frame: u64,
    row: u32,
    id: u32,
    args: *const AtlasValue,
    args_len: u32,
    answer: *mut AtlasValue,
    answer_len: u32,
) -> i32 {
    let made = || {
        let (open, runs) = THREAD.with(|thread| {
            let open = thread.open.get();
            if frame >> FRAME_BITS != thread.number >> FRAME_BITS {
                Err(err!(OTHER_THREAD))
            } else if open.is_null() {
                Err(err!(FRAME_ENDED))
            } else {
                Ok((open.cast::<Open<'_>>(), frame == thread.frame.get()))
            }
        })?;
        // SAFETY: a frame of this thread is open, so `with_frame` is below on this stack with the
        // `Open` this points to, and nobody else uses it: the module that has it borrowed waits
        // for this call, and a call cannot begin inside another, as the engine never calls a
        // module back. Tests `a_frame_kept_after_the_tick_is_refused` and
        // `a_frame_on_another_thread_is_refused`.
        let open = unsafe { &mut *open };
        let (row, count) = (row as usize, args_len as usize);
        // Most calls have few arguments, and the room for all of them costs its writing.
        let (mut few, mut many);
        let room: &mut [Given<'_>] = if count <= FEW_ARGS {
            few = [Given::Whole(0); FEW_ARGS];
            &mut few
        } else {
            many = [Given::Whole(0); MAX_ARGS];
            &mut many
        };
        let given = if !runs {
            Err(err!(FRAME_ENDED))
        } else if !answer.is_null() && !answer.is_aligned() {
            Err(wrong("call", "the answer is not aligned"))
        } else {
            // SAFETY: the contract of `call` in atlas.h: `args_len` values, whose texts stay
            // while this runs. Test `a_null_and_a_wrong_length_are_coded_errors`.
            unsafe { given_all(args, count, room) }
        };
        let given = match given {
            Ok(given) => given,
            // The row that runs has to say so when it fails with this.
            Err(error) => return Err(copy(open.host.refused(row, error))),
        };
        let held = Held(open.held);
        let result = match open.host.call(row, id, given, &held) {
            Ok(value) => Ok(answered(value)),
            Err(error) => Err(copy(error)),
        };
        let count = u32::try_from(open.host.count()).unwrap_or(u32::MAX);
        // SAFETY: the batch is a local of `NativeModule::run`, which is below on this stack; it
        // is only ever used through this pointer while the module runs. Test
        // `a_single_call_ends_its_batch_after_its_row`.
        unsafe { (*open.batch).count = count };
        let value = result?;
        if !answer.is_null() && answer_len > 0 {
            // SAFETY: not null, aligned, and the module says it has room for a value. Test
            // `a_call_by_name_answers_as_the_script_call`.
            unsafe { answer.write(value) };
        }
        Ok(())
    };
    engine_runs(|| guarded(made))
}

/// The refusal `error`, which the host keeps, for the status and the words of this call.
pub(crate) fn copy(error: &AtlasError) -> AtlasError {
    match error {
        AtlasError::Coded(diagnostic) => AtlasError::coded((**diagnostic).clone()),
        AtlasError::NotFound(what) => AtlasError::NotFound(what.clone()),
        AtlasError::InvalidArgument(what) => AtlasError::InvalidArgument(what.clone()),
        other => AtlasError::Internal(other.to_string()),
    }
}

/// `last_error` of the table.
#[expect(unsafe_code, reason = "a module calls it with pointers (ADR 0040)")]
unsafe extern "C" fn last_error(text: *mut u8, room: u32, needed: *mut u32) -> i32 {
    let words = THREAD.try_with(|thread| {
        let words = thread.error.try_borrow();
        words.map(|words| words.clone()).unwrap_or_default()
    });
    let words = words.unwrap_or_default();
    if !needed.is_null() {
        if !needed.is_aligned() {
            return Status::InvalidArgument as i32;
        }
        // SAFETY: not null and aligned, and the module gives a number to write; test
        // `the_words_of_a_refusal_are_cut_between_two_characters`.
        unsafe { needed.write(u32::try_from(words.len()).unwrap_or(u32::MAX)) };
    }
    if text.is_null() {
        return Status::Ok as i32;
    }
    let mut end = words.len().min(room as usize);
    while !words.is_char_boundary(end) {
        end -= 1;
    }
    // SAFETY: `end` is at most `room`, the bytes the module says it has, and at most the length
    // of the words, which are of this function and so not the same memory. Test
    // `the_words_of_a_refusal_are_cut_between_two_characters`.
    unsafe { std::ptr::copy_nonoverlapping(words.as_ptr(), text, end) };
    Status::Ok as i32
}

#[cfg(test)]
mod tests {
    use atlas_core::AtlasError;
    use atlas_script_native::{call_at, Columns, Given, Host, API_LEVEL};

    use super::{call, with_frame, AtlasBatch, MAX_ARGS};

    #[test]
    fn no_call_has_more_arguments_than_there_is_room_for() {
        for number in 1..=API_LEVEL {
            let call = call_at(number).unwrap();
            assert!(call.params.len() <= MAX_ARGS, "{}", call.name);
        }
    }

    /// Answers a call with how many it had before.
    #[derive(Default)]
    struct Counts(i64, Option<AtlasError>);

    impl Host for Counts {
        fn call(
            &mut self,
            _: usize,
            _: u32,
            _: &[Given<'_>],
            _: &dyn Columns,
        ) -> Result<Option<Given<'_>>, &AtlasError> {
            self.0 += 1;
            Ok(None)
        }

        fn refused(&mut self, _: usize, error: AtlasError) -> &AtlasError {
            self.1.insert(error)
        }

        fn count(&self) -> usize {
            1
        }
    }

    #[test]
    fn a_frame_goes_on_after_one_that_ran_inside_it() {
        let mut batch = AtlasBatch {
            size: 0,
            count: 1,
            first: 0,
            row: 0,
            frame: 0,
            dt: 0.0,
            entities: std::ptr::null(),
            columns: std::ptr::null(),
        };
        let at = &raw mut batch;
        #[expect(unsafe_code, reason = "a module calls through pointers")]
        // SAFETY: no arguments and no answer, and the batch of the frames lives through them.
        let asks =
            |frame| unsafe { call(frame, 0, 1, std::ptr::null(), 0, std::ptr::null_mut(), 0) };
        let (mut outer, mut inner) = (Counts::default(), Counts::default());
        with_frame(&mut outer, &[], at, |first| {
            assert_eq!(asks(first), 0);
            let ended = with_frame(&mut inner, &[], at, |second| {
                assert_eq!((asks(second), asks(first)), (0, -8));
                second
            });
            assert_eq!((asks(first), asks(ended)), (0, -8));
            // A number is not used twice.
            with_frame(&mut Counts::default(), &[], at, |third| {
                assert!(third != ended && third != first);
            });
        });
        assert_eq!((outer.0, inner.0), (2, 1));
    }
}
