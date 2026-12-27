//! The pass that finds the entities made in a run whose look changed reads only the chunks
//! written since the last one, and finds what a pass over all of them finds.

use atlas_ecs::{Entity, World};
use atlas_scene::{Look, Mesh};
use proptest::prelude::*;

use super::{Found, Looks, Made};
use crate::Drawable;

fn look(r: f64) -> Look {
    Look {
        r,
        g: 0.0,
        b: 0.0,
        sx: 1.0,
        sy: 1.0,
        sz: 1.0,
        shape: "cuboid".to_owned(),
    }
}

fn mesh(path: u16) -> Mesh {
    Mesh {
        path: format!("assets/{}.gltf", path % 3),
        ..Mesh::default()
    }
}

/// What the run does with what was found: every new entity gets its parts, a lost one loses them.
fn resolve(world: &mut World, found: Found) {
    for (entity, made, _) in found.new {
        world.insert(entity, made);
        world.insert(entity, Drawable::default());
    }
    for entity in found.lost {
        world.remove::<Drawable>(entity);
        world.remove::<Made>(entity);
    }
}

#[test]
fn an_unchanged_look_is_not_compared() {
    let mut world = World::new();
    let boxed = world.spawn((look(1.0),)).unwrap();
    let modelled = world.spawn((mesh(1),)).unwrap();
    let mut looks = Looks::default();
    let mut pass = |world: &mut World| {
        let found = looks.find(world);
        let counts = (found.new.len(), found.lost.len(), found.kept);
        resolve(world, found);
        (counts, looks.compared())
    };
    assert_eq!(pass(&mut world), ((2, 0, 0), 2));
    world.advance_tick();
    assert_eq!(
        pass(&mut world),
        ((0, 0, 2), 2),
        "their parts came after the last pass"
    );
    assert_eq!(pass(&mut world), ((0, 0, 2), 0), "nothing was written");
    world.advance_tick();
    world.get_mut::<Look>(boxed).unwrap().r = 0.5;
    assert_eq!(pass(&mut world), ((1, 0, 2), 1));
    world.advance_tick();
    assert_eq!(pass(&mut world).0, (0, 0, 2));
    assert!(world.set_enabled::<Mesh>(modelled, false));
    assert_eq!(pass(&mut world), ((1, 0, 2), 1), "a mesh turned off");
    world.advance_tick();
    assert_eq!(pass(&mut world).0, (0, 0, 2));
    assert!(world.despawn(boxed));
    assert_eq!(pass(&mut world), ((0, 0, 1), 0), "one less is kept");
    world.set_tick(0);
    assert_eq!(pass(&mut world), ((0, 0, 1), 1), "the tick went back");
}

#[test]
fn what_was_found_and_not_resolved_is_found_again() {
    let mut world = World::new();
    world.spawn((look(1.0),)).unwrap();
    let mut looks = Looks::default();
    assert_eq!(looks.find(&world).new.len(), 1);
    world.advance_tick();
    assert_eq!(looks.find(&world).new.len(), 1);
    world.advance_tick();
    assert_eq!(looks.find(&world).new.len(), 1);
}

proptest! {
    #[test]
    fn a_kept_pass_finds_what_a_fresh_one_finds(
        steps in prop::collection::vec((0_u8..10, any::<u16>(), 0_u8..3), 1..60),
    ) {
        let mut world = World::new();
        let mut looks = Looks::default();
        for (what, who, ticks) in steps {
            let mut all: Vec<Entity> = world.iter_entities().collect();
            all.sort_unstable();
            let entity = all.get(who as usize % all.len().max(1)).copied();
            match (what, entity) {
                (0, _) => drop(world.spawn((look(f64::from(who)),)).unwrap()),
                (1, _) => drop(world.spawn((mesh(who),)).unwrap()),
                (2, Some(e)) => drop(world.despawn(e)),
                (3, Some(e)) => drop(world.insert(e, look(f64::from(who % 5)))),
                (4, Some(e)) => drop(world.insert(e, mesh(who))),
                (5, Some(e)) => drop(world.remove::<Look>(e)),
                (6, Some(e)) => drop(world.remove::<Mesh>(e)),
                (7, Some(e)) => drop(world.set_enabled::<Look>(e, who % 2 == 0)),
                (8, _) => world.set_tick(world.tick().saturating_sub(who.into())),
                (9, _) => {
                    let mut other = World::new();
                    other.spawn((look(1.0),)).unwrap();
                    other.set_tick(world.tick());
                    drop(world.replace(other));
                }
                _ => {}
            }
            (0..ticks).for_each(|_| world.advance_tick());
            let found = looks.find(&world);
            prop_assert_eq!(&found, &Looks::default().find(&world));
            resolve(&mut world, found);
        }
    }
}
