//! The C interface of the engine for the scripts of a game (`docs/modules/atlas-capi.md`): the
//! shell between a library and `atlas-script-native`, which has everything that can be safe.
//!
//! - [`open`] opens the library of a module once and gives a [`NativeModule`], which runs its
//!   functions for a batch.
//! - [`TABLE`] is what every module gets: three functions, through which it finds and makes the
//!   engine calls.
//! - The structures are those of `include/atlas.h`, which is made from the table of calls
//!   (`atlas_script_native::c_header`).
//!
//! This is one of the few crates with `unsafe` (ADR 0040): each block says what it counts on and
//! which test holds it. What the engine gets from a module is checked for what can be checked
//! (null, alignment, lengths, numbers, UTF-8, thread and time); a pointer to memory that is not
//! there cannot be, as the code of a project is trusted.

#[cfg(not(target_pointer_width = "64"))]
compile_error!("the C interface is for machines of 64 bits (ADR 0049)");
#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
compile_error!("say in floats.rs how this processor keeps its floating-point state");

pub mod errors;
mod floats;
mod library;
mod module;
mod table;

pub use library::{open, ENTRY};
pub use module::{
    AtlasComponent, AtlasLeaf, AtlasModuleEntry, AtlasNativeModuleInfo, AtlasScript, AtlasTick,
    NativeModule, PARALLEL,
};
pub use table::{
    AtlasBatch, AtlasFailure, AtlasHostApi, AtlasStr, AtlasValue, MAX_TEXT, TABLE, TAG_HANDLE,
    TAG_NONE, TAG_NUMBER, TAG_TEXT, TAG_WHOLE, TAG_YES_NO,
};
