//! What a refusal says: the row that failed has the reason of its own newest refused call, also
//! when the shell refused it, and a script that asks for one number twice is not loaded.

use std::cell::Cell;

use atlas_capi::{AtlasComponent, AtlasStr, AtlasValue, TABLE, TAG_TEXT};
use atlas_ecs::World;
use atlas_script::EntitySinks;
use atlas_script_native::LeafType::{F32, F64, I32};

use crate::support::{
    codes, component, loaded, real, script, str_of, system, tick, value, Leaf, Row, Spot,
};

script!(nothing, |_row| Ok(()));

#[test]
fn a_component_or_a_number_asked_for_twice_is_refused() {
    let refusal = |components: Vec<AtlasComponent>| {
        let loaded = loaded(vec![script("twice.native", components, nothing)]);
        loaded.unwrap_err().to_string()
    };
    let (x, count) = (("x", F64, true), ("count", I32, false));
    let spot = |write, leaves: &[Leaf]| component("Spot", write, leaves);
    // The second one's writes would be lost, or put the old number back.
    let twice = refusal(vec![spot(true, &[x]), spot(true, &[count])]);
    assert!(twice.starts_with("ATL-CAPI-0015"), "{twice}");
    assert!(twice.contains("Spot"), "{twice}");
    for again in [x, ("x", F64, false), ("x", F32, true)] {
        let twice = refusal(vec![spot(true, &[x, count, again])]);
        assert!(twice.starts_with("ATL-CAPI-0015"), "{twice}");
        assert!(twice.contains("Spot.x"), "{twice}");
    }
    let good = vec![
        spot(true, &[x, count]),
        component("Speed", false, &[("x", F64, false)]),
    ];
    assert!(loaded(vec![script("once.native", good, nothing)]).is_ok());
}

script!(asks_for_no_call, |row| {
    if row.at == 1 {
        row.call("wheel.stop", ">", &[])
            .map_err(|_| (String::new(), 0))?;
    }
    Ok(())
});

/// A world of three spots.
fn three() -> World {
    let mut world = World::new();
    for _ in 0..3 {
        world.spawn((Spot::default(),)).unwrap();
    }
    world
}

#[test]
fn a_failed_row_after_a_good_one_says_that_the_call_does_not_exist() {
    let spot = component("Spot", false, &[("x", F64, false)]);
    let mut system = system(vec![script("asks.native", vec![spot], asks_for_no_call)]);
    let mut world = three();
    let entities: Vec<_> = world.iter_entities().collect();
    let failures = tick(&mut system, 1, &mut world, EntitySinks::default());
    assert_eq!(
        codes(&failures),
        [(Some(entities[1]), "ATL-CAPI-0014".to_owned())]
    );
}

thread_local! {
    /// Which of the wrong calls the script makes.
    static WRONG: Cell<usize> = const { Cell::new(0) };
}

/// Makes the wrong call at `which` for `row`; its status.
#[expect(unsafe_code, reason = "a module calls through pointers")]
fn wrong_call(row: Row, which: usize) -> i32 {
    let one = real(1.0);
    let not_text = [0xff_u8, 0xfe];
    let of_text = |text: *const u8, length| AtlasValue {
        length,
        ..value(TAG_TEXT, text.expose_provenance() as u64)
    };
    let texts = [
        of_text(not_text.as_ptr(), 2),
        of_text(std::ptr::null(), 2),
        of_text(not_text.as_ptr(), u32::MAX),
    ];
    let (no_kind, no_flag) = (value(9, 0), value(3, 7));
    let odd = std::ptr::without_provenance::<AtlasValue>(4);
    let of = |name: &str, shape: &str| -> (AtlasStr, AtlasStr) { (str_of(name), str_of(shape)) };
    let (sin, down) = (of("math.sin", "f64>f64"), of("input.down", "name>bool"));
    let ((name, shape), args, count): (_, *const AtlasValue, u32) = match which {
        0..=2 => (down, &raw const texts[which], 1),
        3 => (sin, &raw const no_kind, 1),
        4 => (sin, &raw const no_flag, 1),
        5 => (sin, &raw const one, 17),
        6 => (sin, std::ptr::null(), 1),
        7 => (sin, odd, 1),
        _ => (sin, &raw const one, 1),
    };
    let mut room = value(0, 0);
    let answer = if which == 8 {
        odd.cast_mut()
    } else {
        &raw mut room
    };
    // SAFETY: texts and arguments that live through the calls, and what is wrong is refused
    // before it is followed.
    unsafe {
        let frame = (*row.batch).frame;
        // The frame of another call on this thread.
        let frame = if which == 9 { frame - 1 } else { frame };
        let id = (TABLE.find_call)(name, shape);
        (TABLE.call)(frame, row.at as u32, id, args, count, answer, 1)
    }
}

script!(asks_wrongly, |row| {
    if row.at == 1 {
        // An older refusal of the same row, which is not the reason.
        let older = row.call("math.sin", "f64>f64", &[crate::support::whole(1)]);
        assert_eq!(older.unwrap_err(), -1);
        if wrong_call(row, WRONG.get()) != 0 {
            return Err((String::new(), 0));
        }
    }
    Ok(())
});

#[test]
fn a_row_says_what_the_shell_refused() {
    let spot = component("Spot", false, &[("x", F64, false)]);
    let mut system = system(vec![script("wrong.native", vec![spot], asks_wrongly)]);
    let says = [
        "not UTF-8",
        "null and has a length",
        "longer than a megabyte",
        "no kind the engine knows",
        "neither 0 nor 1",
        "more arguments than any call",
        "the arguments are null or not aligned",
        "the arguments are null or not aligned",
        "the answer is not aligned",
        "The frame of this call has ended",
    ];
    for (which, says) in says.into_iter().enumerate() {
        WRONG.set(which);
        let mut world = three();
        let entities: Vec<_> = world.iter_entities().collect();
        let failures = tick(&mut system, 1, &mut world, EntitySinks::default());
        assert_eq!(failures.len(), 1, "{which}: {failures:?}");
        assert_eq!(failures[0].entity, Some(entities[1]), "{which}");
        let said = failures[0].error.to_string();
        assert!(said.contains(says), "{which}: {said}");
    }
}
