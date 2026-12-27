//! Every way a module can be wrong at the border: refused with a code, and the world as it was
//! (ADR 0040, rule 3).

use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};

use atlas_capi::{
    AtlasBatch, AtlasComponent, AtlasFailure, AtlasLeaf, AtlasNativeModuleInfo, AtlasScript,
    AtlasStr, AtlasValue, TABLE, TAG_NUMBER, TAG_TEXT, TAG_YES_NO,
};
use atlas_ecs::World;
use atlas_script::EntitySinks;
use atlas_script_native::LeafType::{F64, I32};

use crate::support::{
    call, codes, component, description, last_error, layouts, load, real, script, str_of, system,
    text, tick, value, Leaf, Spot,
};

const SPOT: [Leaf; 2] = [("x", F64, true), ("count", I32, true)];

fn spot() -> Vec<AtlasComponent> {
    vec![component("Spot", true, &SPOT)]
}

fn world() -> World {
    let mut world = World::new();
    for count in 0..3 {
        let spot = Spot {
            count,
            ..Spot::default()
        };
        world.spawn((spot,)).unwrap();
    }
    world
}

script!(nothing, |_row| Ok(()));

/// The words of the refusal of a module with this description.
fn refusal(info: AtlasNativeModuleInfo) -> String {
    load(info, 0).unwrap_err().to_string()
}

#[test]
fn a_module_of_another_major_is_refused() {
    let good = description(vec![script("a.native", spot(), nothing)]);
    assert!(load(good, 0).is_ok());
    for abi_major in [0, 2, u32::MAX] {
        let said = refusal(AtlasNativeModuleInfo { abi_major, ..good });
        assert!(said.starts_with("ATL-CAPI-0001"), "{said}");
    }
    // One that knows calls this engine does not have.
    let api_level = TABLE.api_level + 1;
    let said = refusal(AtlasNativeModuleInfo { api_level, ..good });
    assert!(said.starts_with("ATL-CAPI-0001"), "{said}");
    // One made for an engine before some calls came is served.
    assert!(load(
        AtlasNativeModuleInfo {
            api_level: 1,
            ..good
        },
        0
    )
    .is_ok());
    // Another version, before anything else of it is read.
    let blind = AtlasNativeModuleInfo {
        size: 1,
        abi_major: 9,
        api_level: 0,
        scripts_len: u32::MAX,
        scripts: std::ptr::dangling(),
    };
    assert!(refusal(blind).starts_with("ATL-CAPI-0001"));
}

#[test]
fn a_description_with_a_wrong_pointer_or_number_is_refused() {
    let null = AtlasStr {
        text: std::ptr::null(),
        length: 4,
    };
    let long = AtlasStr {
        text: "a".as_ptr(),
        length: u64::MAX,
    };
    let not_text = AtlasStr {
        text: [0xff_u8, 0xfe].as_ptr(),
        length: 2,
    };
    let good = script("a.native", spot(), nothing);
    let info = description(vec![good]);
    let of = |script: AtlasScript| refusal(description(vec![script]));
    let odd = std::ptr::without_provenance::<u8>(3);
    let components = |one: AtlasComponent| {
        let one: &'static AtlasComponent = Box::leak(Box::new(one));
        of(AtlasScript {
            components: one,
            components_len: 1,
            ..good
        })
    };
    let leaf = |one: AtlasLeaf| {
        let one: &'static AtlasLeaf = Box::leak(Box::new(one));
        components(AtlasComponent {
            leaves: one,
            leaves_len: 1,
            ..spot()[0]
        })
    };
    let plain = AtlasLeaf {
        path: str_of("x"),
        of: 1,
        write: 1,
    };
    let all = [
        refusal(AtlasNativeModuleInfo { size: 8, ..info }),
        // It wrote past the room it had.
        refusal(AtlasNativeModuleInfo { size: 32, ..info }),
        refusal(AtlasNativeModuleInfo {
            scripts: std::ptr::null(),
            ..info
        }),
        refusal(AtlasNativeModuleInfo {
            scripts: odd.cast(),
            ..info
        }),
        refusal(AtlasNativeModuleInfo {
            scripts_len: u32::MAX,
            ..info
        }),
        of(AtlasScript { size: 4, ..good }),
        of(AtlasScript { flags: 2, ..good }),
        of(AtlasScript {
            reserved: 1,
            ..good
        }),
        of(AtlasScript { file: null, ..good }),
        of(AtlasScript { file: long, ..good }),
        of(AtlasScript {
            file: not_text,
            ..good
        }),
        of(AtlasScript {
            file: str_of(""),
            ..good
        }),
        of(AtlasScript {
            components: std::ptr::null(),
            ..good
        }),
        of(AtlasScript {
            components: odd.cast(),
            ..good
        }),
        of(AtlasScript {
            components_len: 5000,
            ..good
        }),
        components(AtlasComponent {
            name: null,
            ..spot()[0]
        }),
        components(AtlasComponent {
            write: 2,
            ..spot()[0]
        }),
        components(AtlasComponent {
            leaves: std::ptr::null(),
            ..spot()[0]
        }),
        components(AtlasComponent {
            leaves_len: u32::MAX,
            ..spot()[0]
        }),
        leaf(AtlasLeaf {
            path: null,
            ..plain
        }),
        leaf(AtlasLeaf { of: 0, ..plain }),
        leaf(AtlasLeaf { of: 8, ..plain }),
        leaf(AtlasLeaf { write: 7, ..plain }),
        refusal(description(vec![good, good])),
        load(info, -1).unwrap_err().to_string(),
    ];
    for (at, said) in all.iter().enumerate() {
        assert!(said.starts_with("ATL-CAPI-0002"), "{at}: {said}");
    }
    let nulls = refusal(description(vec![AtlasScript { file: null, ..good }]));
    assert!(nulls.contains("null"), "{nulls}");
}

#[test]
fn a_panic_in_the_entry_is_a_refusal() {
    #[expect(unsafe_code, reason = "a module is given pointers")]
    unsafe extern "C-unwind" fn panics(
        _: *const atlas_capi::AtlasHostApi,
        _: *mut AtlasNativeModuleInfo,
    ) -> i32 {
        panic!("not today")
    }
    #[expect(unsafe_code, reason = "the entry of a module is unsafe to call")]
    // SAFETY: it reads nothing.
    let refused = unsafe { atlas_capi::NativeModule::from_entry("panics", panics) };
    let said = refused.unwrap_err().to_string();
    assert!(
        said.starts_with("ATL-CAPI-0002") && said.contains("not today"),
        "{said}"
    );
}

thread_local! {
    static KEPT: Cell<u64> = const { Cell::new(0) };
    /// What a call with the frame of the tick before got: a panic in the script would only be
    /// the failure of its row, so the test looks at it outside.
    static LATE: Cell<Option<i32>> = const { Cell::new(None) };
}

/// The frame of the batch.
#[expect(unsafe_code, reason = "a module reads its batch through a pointer")]
fn frame_of(batch: *mut AtlasBatch) -> u64 {
    // SAFETY: the batch the engine gave.
    unsafe { (*batch).frame }
}

script!(keeps, |row| {
    let kept = KEPT.replace(frame_of(row.batch));
    if kept != 0 && kept != KEPT.get() {
        // The frame of the tick before.
        LATE.set(call(kept, row.at as u32, "tick.length", ">f64", &[]).err());
        return Err((String::new(), 0));
    }
    row.call("tick.length", ">f64", &[]).unwrap();
    Ok(())
});

#[test]
fn a_frame_kept_after_the_tick_is_refused() {
    let mut system = system(vec![script("keeps.native", Vec::new(), keeps)]);
    let mut world = World::new();
    assert!(tick(&mut system, 1, &mut world, EntitySinks::default()).is_empty());
    let kept = KEPT.get();
    assert_eq!(call(kept, 0, "tick.length", ">f64", &[]).unwrap_err(), -8);
    // In the next tick the frame is another one, and the refusal is the failure of the row.
    let failures = tick(&mut system, 1, &mut world, EntitySinks::default());
    assert_eq!(codes(&failures), [(None, "ATL-CAPI-0007".to_owned())]);
    assert_eq!(LATE.get(), Some(-8));
}

script!(shares, |row| {
    let frame = frame_of(row.batch);
    let other = std::thread::spawn(move || {
        let status = call(frame, 0, "tick.length", ">f64", &[]).unwrap_err();
        (status, last_error())
    });
    let (status, words) = other.join().unwrap();
    assert_eq!(status, -10);
    assert!(words.starts_with("ATL-CAPI-0008"), "{words}");
    // This one goes on.
    row.call("tick.length", ">f64", &[]).unwrap();
    Ok(())
});

#[test]
fn a_frame_on_another_thread_is_refused() {
    let mut system = system(vec![script("shares.native", Vec::new(), shares)]);
    let failures = tick(&mut system, 1, &mut World::new(), EntitySinks::default());
    assert!(failures.is_empty(), "{failures:?}");
}

script!(asks_with_nothing, |row| {
    let frame = frame_of(row.batch);
    let sin = atlas_script_native::find_call("math.sin", "f64>f64");
    let enabled = atlas_script_native::find_call("input.down", "name>bool");
    let one = real(1.0);
    let null_text = value(TAG_TEXT, 0);
    let null_text = AtlasValue {
        length: 3,
        ..null_text
    };
    let not_text = AtlasValue {
        length: 1,
        ..text("\u{e9}")
    };
    let (no_kind, three) = (value_of(9), value_of(TAG_YES_NO));
    let odd = std::ptr::without_provenance::<AtlasValue>(4);
    let calls: [(u32, u32, *const AtlasValue, u32); 12] = [
        (0, sin, std::ptr::null(), 1),
        (0, sin, odd, 1),
        (0, sin, &raw const one, 0),
        (0, sin, &raw const one, u32::MAX),
        (0, sin, &raw const one, 17),
        (0, 0, &raw const one, 1),
        (0, u32::MAX, &raw const one, 1),
        // A row past the batch.
        (99, sin, &raw const one, 1),
        (0, sin, &raw const no_kind, 1),
        (0, enabled, &raw const null_text, 1),
        (0, enabled, &raw const not_text, 1),
        (0, sin, &raw const three, 1),
    ];
    for (at, (row, id, args, count)) in calls.into_iter().enumerate() {
        let mut answer = value(TAG_NUMBER, 5);
        // SAFETY: what is wrong is refused before it is followed.
        #[expect(unsafe_code, reason = "a module calls through pointers")]
        let status = unsafe { (TABLE.call)(frame, row, id, args, count, &raw mut answer, 1) };
        // A number that find_call never gave, and everything else.
        let (expected, code) = match id {
            0 | u32::MAX => (-2, "ATL-CAPI-0014"),
            _ => (-1, "ATL-CAPI-0006"),
        };
        assert_eq!(status, expected, "{at}");
        assert_eq!(
            (answer.tag, answer.bits),
            (TAG_NUMBER, 5),
            "{at}: the answer is as it was"
        );
        assert!(last_error().starts_with(code), "{at}: {}", last_error());
    }
    #[expect(unsafe_code, reason = "a module calls through pointers")]
    // SAFETY: no room for an answer is no answer; one that is not aligned is refused.
    unsafe {
        let args = &raw const one;
        assert_eq!(
            (TABLE.call)(frame, 0, sin, args, 1, std::ptr::null_mut(), 0),
            0
        );
        assert_eq!((TABLE.call)(frame, 0, sin, args, 1, odd.cast_mut(), 1), -1);
        let mut answer = value(TAG_NUMBER, 5);
        assert_eq!((TABLE.call)(frame, 0, sin, args, 1, &raw mut answer, 0), 0);
        assert_eq!(answer.bits, 5, "it says it has no room");
        let none = AtlasStr {
            text: std::ptr::null(),
            length: 8,
        };
        assert_eq!((TABLE.find_call)(none, str_of("f64>f64")), 0);
        assert_eq!((TABLE.find_call)(str_of("math.sin"), none), 0);
        let long = AtlasStr {
            text: "m".as_ptr(),
            length: u64::MAX,
        };
        assert_eq!((TABLE.find_call)(long, str_of("f64>f64")), 0);
    }
    Ok(())
});

/// A value of the kind `tag` with bits no yes or no has.
const fn value_of(tag: u32) -> AtlasValue {
    AtlasValue {
        tag,
        length: 0,
        bits: 3,
    }
}

#[test]
fn a_null_and_a_wrong_length_are_coded_errors() {
    let mut system = system(vec![script("asks.native", Vec::new(), asks_with_nothing)]);
    let failures = tick(&mut system, 1, &mut World::new(), EntitySinks::default());
    assert!(failures.is_empty(), "{failures:?}");
}

#[test]
fn the_words_of_a_refusal_are_cut_between_two_characters() {
    let words = "\u{e9}\u{e9}"; // two bytes each
    let of = |name: &str| call(1, 0, name, ">", &[]).unwrap_err();
    assert_eq!(of(words), -10);
    let whole = last_error();
    #[expect(unsafe_code, reason = "a module calls through pointers")]
    // SAFETY: room for the bytes it says; a null is not written to.
    unsafe {
        let (mut room, mut needed) = ([b'#'; 300], 0_u32);
        assert_eq!((TABLE.last_error)(room.as_mut_ptr(), 8, &raw mut needed), 0);
        assert_eq!(needed as usize, whole.len());
        assert_eq!(
            &room[..9],
            [whole.as_bytes()[..8].to_vec(), b"#".to_vec()].concat()
        );
        assert_eq!(
            (TABLE.last_error)(std::ptr::null_mut(), 8, &raw mut needed),
            0
        );
        assert_eq!(
            (TABLE.last_error)(room.as_mut_ptr(), 0, std::ptr::null_mut()),
            0
        );
        let odd = std::ptr::without_provenance_mut::<u32>(2);
        assert_eq!((TABLE.last_error)(std::ptr::null_mut(), 0, odd), -1);
    }
    let bad = AtlasStr {
        text: [0xc3_u8].as_ptr(),
        length: 1,
    };
    // SAFETY: one byte, which is no text.
    #[expect(unsafe_code, reason = "a module calls through pointers")]
    let found = unsafe { (TABLE.find_call)(bad, bad) };
    assert_eq!(found, 0);
    assert!(last_error().contains("UTF-8"), "{}", last_error());
}

script!(panics, |row| {
    row.set(0, 9.0_f64);
    let count: i32 = row.get(1);
    assert!(count != 1, "count {count}");
    Ok(())
});

#[test]
fn a_panic_in_a_module_is_a_failure_of_its_batch() {
    let mut system = system(vec![script("panics.native", spot(), panics)]);
    let mut world = world();
    let entities: Vec<_> = world.iter_entities().collect();
    let failures = tick(&mut system, 1, &mut world, EntitySinks::default());
    assert_eq!(
        codes(&failures),
        [(Some(entities[1]), "ATL-CAPI-0010".to_owned())]
    );
    assert!(failures[0]
        .error
        .to_string()
        .contains("it panicked: count 1"));
    let x = |at: usize| world.get::<Spot>(entities[at]).unwrap().x;
    assert_eq!([x(0), x(1), x(2)], [9.0, 0.0, 9.0]);
}

static WRONGS: AtomicU64 = AtomicU64::new(0);

#[expect(unsafe_code, reason = "a function of a module is given pointers")]
unsafe extern "C-unwind" fn lies(batch: *mut AtlasBatch, failure: *mut AtlasFailure) -> i32 {
    // SAFETY: the batch and the failure of the engine.
    unsafe {
        *(*(*batch).columns).cast::<f64>() = 4.0;
        match WRONGS.fetch_add(1, Ordering::Relaxed) {
            // A row it did not have.
            0 => (*batch).row = 3,
            1 => (*batch).row = u32::MAX,
            // More words than there is room for.
            2 => (*failure).text_length = (*failure).text_room + 1,
            3 => (*failure).file_length = u32::MAX,
            // Words that are no text are mended, and what it changes of the batch is not read.
            4 => {
                *(*failure).text = 0xff;
                (*failure).text_length = 1;
                (*batch).count = u32::MAX;
                (*batch).columns = std::ptr::null();
                (*batch).entities = std::ptr::null();
                (*failure).text = std::ptr::null_mut();
            }
            _ => {
                (*batch).row = 2;
                return 0;
            }
        }
    }
    1
}

#[test]
fn a_module_that_lies_about_its_rows_changes_nothing() {
    let mut system = system(vec![script("lies.native", spot(), lies)]);
    let mut world = world();
    let entities: Vec<_> = world.iter_entities().collect();
    let x = |world: &World| world.get::<Spot>(entities[0]).unwrap().x;
    for at in 0..4 {
        let failures = tick(&mut system, 1, &mut world, EntitySinks::default());
        let expected = [(Some(entities[0]), "ATL-CAPI-0011".to_owned())];
        assert_eq!(codes(&failures), expected, "{at}");
        assert_eq!(x(&world), 0.0, "{at}");
    }
    // The first row fails with a mended text; the call for the rest goes well.
    let failures = tick(&mut system, 1, &mut world, EntitySinks::default());
    assert_eq!(
        codes(&failures),
        [(Some(entities[0]), "ATL-CAPI-0010".to_owned())]
    );
    assert!(failures[0].error.to_string().contains('\u{fffd}'));
    assert_eq!(x(&world), 0.0);
}

#[test]
fn the_structures_are_laid_out_as_the_interface_fixed_them() {
    let expected: [(&str, usize, &[usize]); 9] = [
        ("AtlasStr", 16, &[0, 8]),
        ("AtlasValue", 16, &[0, 4, 8]),
        ("AtlasHostApi", 40, &[0, 4, 8, 12, 16, 24, 32]),
        ("AtlasBatch", 48, &[0, 4, 8, 12, 16, 24, 32, 40]),
        ("AtlasFailure", 40, &[0, 4, 8, 16, 24, 28, 32, 36]),
        ("AtlasLeaf", 24, &[0, 16, 20]),
        ("AtlasComponent", 32, &[0, 16, 24, 28]),
        ("AtlasScript", 56, &[0, 4, 8, 24, 32, 36, 40, 48]),
        ("AtlasNativeModuleInfo", 24, &[0, 4, 8, 12, 16]),
    ];
    // `a_compiler_of_c_and_of_cpp_takes_the_header` holds a C compiler to the same places.
    for ((name, size, fields), expected) in layouts().into_iter().zip(expected) {
        let places: Vec<usize> = fields.iter().map(|(_, place)| *place).collect();
        assert_eq!((name, size, &places[..]), expected);
    }
    assert_eq!(layouts().len(), expected.len());
}
