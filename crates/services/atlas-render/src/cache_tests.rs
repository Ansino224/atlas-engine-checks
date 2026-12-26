//! The composed shaders kept between runs (SH-6): a second run composes nothing, a change of
//! anything a shader is made from is another shader, and what is damaged or broken is composed
//! again. None of them needs a graphics card.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use atlas_shader::{OptionMode, ShaderCache, ShaderRules};

use crate::variant_tests::{module, rock, SURFACE};
use crate::Surface;

/// Keeps the shaders in memory and counts what it is asked.
#[derive(Debug, Default)]
struct Memory {
    kept: Mutex<BTreeMap<String, String>>,
    /// The shaders found and the ones put.
    counts: Mutex<[u32; 2]>,
}

impl ShaderCache for Memory {
    fn get(&self, made_of: &str) -> Option<String> {
        let found = self.kept.lock().unwrap().get(made_of).cloned();
        self.counts.lock().unwrap()[0] += u32::from(found.is_some());
        found
    }

    fn put(&self, made_of: &str, text: &str) {
        self.counts.lock().unwrap()[1] += 1;
        let mut kept = self.kept.lock().unwrap();
        kept.insert(made_of.to_owned(), text.to_owned());
    }
}

impl Memory {
    /// The shaders found and put since the last call.
    fn counts(&self) -> [u32; 2] {
        std::mem::take(&mut *self.counts.lock().unwrap())
    }
}

/// The hashes of the root and of one variant of the surface `text`, whose options are `mode`.
fn run(cache: &Arc<Memory>, mode: OptionMode, text: &str) -> (u64, u64, Arc<Surface>) {
    let kept = Some(Arc::clone(cache) as Arc<dyn ShaderCache>);
    let rules = ShaderRules::default();
    let surface = Surface::compile_kept(rock([mode; 3]), &[module(text)], &rules, kept).unwrap();
    let options = surface.material_type().option_bits(&[1, 1, 0]);
    (
        surface.key(),
        surface.shader_hash(options).unwrap(),
        surface,
    )
}

#[test]
fn a_second_run_composes_nothing() {
    let cache = Arc::new(Memory::default());
    let (root, variant, _) = run(&cache, OptionMode::Static, SURFACE);
    assert_eq!(cache.counts(), [0, 2], "the root and the variant");
    let (again, variant_again, _) = run(&cache, OptionMode::Static, SURFACE);
    assert_eq!(cache.counts(), [2, 0]);
    assert_eq!((again, variant_again), (root, variant));
    // The same as with no cache.
    let plain = Surface::compile(rock([OptionMode::Static; 3]), &[module(SURFACE)]).unwrap();
    assert_eq!(plain.key(), root);
}

#[test]
fn a_change_of_what_a_shader_is_made_from_is_another_shader() {
    let cache = Arc::new(Memory::default());
    let (root, ..) = run(&cache, OptionMode::Static, SURFACE);
    cache.counts();
    let (other, ..) = run(&cache, OptionMode::Static, &SURFACE.replace("0.4", "0.3"));
    assert_eq!(cache.counts(), [0, 2], "the text of a module");
    assert_ne!(other, root);
    run(&cache, OptionMode::Specialize, SURFACE);
    assert_eq!(cache.counts(), [0, 2], "the mode of an option");
}

#[test]
fn the_options_nothing_reads_are_kept_too() {
    let cache = Arc::new(Memory::default());
    let plain = "fn surface(input: SurfaceInput) -> SurfaceOutput {
    var out = surface_defaults(input);
    out.emissive.g *= f32(option_layers());
    return out;
}
";
    for _ in 0..2 {
        let (.., made) = run(&cache, OptionMode::Dynamic, plain);
        assert_eq!(made.unread_options(), ["o_moss", "o_tone"]);
    }
    assert_eq!(cache.counts(), [1, 1]);
}

#[test]
fn a_damaged_entry_is_composed_again_and_repaired() {
    let cache = Arc::new(Memory::default());
    let (root, variant, _) = run(&cache, OptionMode::Static, SURFACE);
    for text in cache.kept.lock().unwrap().values_mut() {
        "nonsense".clone_into(text);
    }
    cache.counts();
    let (again, variant_again, _) = run(&cache, OptionMode::Static, SURFACE);
    assert_eq!((again, variant_again), (root, variant));
    assert_eq!(cache.counts(), [2, 2], "found, not read, put again");
}

#[test]
fn a_broken_shader_is_not_kept() {
    let cache = Arc::new(Memory::default());
    let kept = Some(Arc::clone(&cache) as Arc<dyn ShaderCache>);
    let broken = module(&SURFACE.replace("surface_defaults", "no_such_function"));
    let rock = rock([OptionMode::Static; 3]);
    let rules = ShaderRules::default();
    assert!(Surface::compile_kept(rock, &[broken], &rules, kept).is_err());
    assert_eq!(cache.counts(), [0, 0]);
}
