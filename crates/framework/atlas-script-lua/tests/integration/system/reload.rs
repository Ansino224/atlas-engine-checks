//! Live reload of a Lua script: the new text is loaded into a new sandboxed state with the old
//! one's limits; a text that does not load leaves the old chunk running and its refusal names
//! the line. The new state starts fresh (Lua globals are not carried: the module page says why).

use atlas_ecs::World;
use atlas_script_as::Bindings;

use super::common::{self, get, load, mover, run};

#[test]
fn lua_reload_keeps_the_old_chunk_on_error() {
    let mut world = World::new();
    let a = world.spawn((mover(1.0, 0.0, 0),)).unwrap();
    let mut old = load(
        "access = { writes = { \"Mover\" } }\n\
         function tick(e) e.Mover.count = e.Mover.count + 1 end\n",
    );
    assert!(run(&mut old, &mut world).is_empty());
    let bindings = Bindings::from_registry(&common::types());
    let broken = "access = { writes = { \"Mover\" } }\n\
                  function tick(e)\n\
                  e.Mover.count = = 2\n\
                  end\n";
    let error = old.reload(broken, &bindings).unwrap_err();
    let d = error.to_diagnostic();
    assert_eq!(d.code.to_string(), "ATL-LUA-0001", "{d:?}");
    assert!(
        d.context.iter().any(|(k, v)| k == "line" && v == "3"),
        "the refusal names line 3: {d:?}"
    );
    // The old chunk runs on.
    assert!(run(&mut old, &mut world).is_empty());
    assert_eq!(get(&world, a).count, 2);
    // A good text replaces it, with the old limits.
    let mut new = old
        .reload(
            "access = { writes = { \"Mover\" } }\n\
             function tick(e) e.Mover.count = e.Mover.count + 10 end\n",
            &bindings,
        )
        .unwrap();
    assert_eq!(new.file(), "test.lua");
    assert!(run(&mut new, &mut world).is_empty());
    assert_eq!(get(&world, a).count, 12);
}

#[test]
fn a_runtime_error_in_the_top_level_names_its_line_too() {
    let old = load("access = {}\nfunction tick(e) end\n");
    let bindings = Bindings::from_registry(&common::types());
    let error = old
        .reload(
            "access = {}\nlocal x = nil\nlocal y = x.field\nfunction tick(e) end\n",
            &bindings,
        )
        .unwrap_err();
    let d = error.to_diagnostic();
    assert!(
        d.context.iter().any(|(k, v)| k == "line" && v == "3"),
        "{d:?}"
    );
}
