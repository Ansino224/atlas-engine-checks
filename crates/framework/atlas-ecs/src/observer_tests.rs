//! Tests of `observer`.

use std::sync::{Arc, Mutex};

use atlas_core::AtlasError;

use crate::{Access, World};

#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Hp(u32);
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Armor(u32);
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Seen(u32);

type Log = Arc<Mutex<Vec<String>>>;

fn log() -> Log {
    Arc::new(Mutex::new(Vec::new()))
}

fn lines(log: &Log) -> Vec<String> {
    log.lock().map(|l| l.clone()).unwrap_or_default()
}

fn push(log: &Log, line: String) {
    if let Ok(mut l) = log.lock() {
        l.push(line);
    }
}

#[test]
fn observer_on_add_runs_once_per_insert() {
    let mut w = World::new();
    let seen = log();
    let sink = seen.clone();
    w.on_add::<Hp>("count_hp", Access::new().reads::<Hp>(), move |ctx, e| {
        let hp = ctx.get::<Hp>(e)?.map_or(0, |h| h.0);
        push(&sink, format!("{}:{hp}", e.index()));
        Ok(())
    });
    let a = w.spawn((Hp(5),)).unwrap();
    let b = w.spawn((Armor(1),)).unwrap();
    assert!(w.insert(b, Hp(7)));
    // Replacing an existing value is not an add.
    assert!(w.insert(a, Hp(6)));
    w.run_observers().unwrap();
    assert_eq!(lines(&seen), vec!["0:6".to_owned(), "1:7".to_owned()]);
    // Nothing new: a second run fires nothing.
    w.advance_tick();
    w.run_observers().unwrap();
    assert_eq!(lines(&seen).len(), 2);
}

#[test]
fn observer_on_remove_sees_the_removed_value() {
    let mut w = World::new();
    let seen = log();
    let sink = seen.clone();
    w.on_remove::<Hp>("last_hp", Access::new(), move |ctx, e, hp| {
        let alive = ctx.is_alive(e);
        push(&sink, format!("{}:{}:{alive}", e.index(), hp.0));
        Ok(())
    });
    let a = w.spawn((Hp(3), Armor(2))).unwrap();
    let b = w.spawn((Hp(9),)).unwrap();
    let c = w.spawn((Armor(4),)).unwrap();
    assert!(w.remove::<Hp>(a));
    assert!(w.despawn(b));
    assert!(w.despawn(c));
    w.run_observers().unwrap();
    assert_eq!(
        lines(&seen),
        vec!["0:3:true".to_owned(), "1:9:false".to_owned()]
    );
    assert_eq!(w.get::<Armor>(a), Some(&Armor(2)));
    w.advance_tick();
    w.run_observers().unwrap();
    assert_eq!(lines(&seen).len(), 2);
}

#[test]
fn observer_on_change_runs_after_the_writing_system() {
    let mut w = World::new();
    let quiet = w.spawn((Hp(1),)).unwrap();
    let loud = w.spawn((Hp(1), Armor(0))).unwrap();
    w.on_change::<Hp>(
        "mirror",
        Access::new().reads::<Hp>().writes::<Seen>(),
        |ctx, e| {
            let hp = ctx.get::<Hp>(e)?.map_or(0, |h| h.0);
            ctx.commands().insert(e, Seen(hp));
            Ok(())
        },
    );
    // The first run sees everything created before it.
    w.run_observers().unwrap();
    w.advance_tick();
    assert_eq!(w.get::<Seen>(quiet), Some(&Seen(1)));
    // A system writes `Hp` of the entities that have armour; the observer runs after it.
    w.for_each::<(&mut Hp, &Armor)>(|_, (hp, _)| hp.0 = 40)
        .unwrap();
    w.run_observers().unwrap();
    w.advance_tick();
    assert_eq!(w.get::<Seen>(loud), Some(&Seen(40)));
    assert_eq!(w.get::<Seen>(quiet), Some(&Seen(1)));
    // Writing another component does not run the `Hp` observer.
    w.insert(quiet, Seen(99));
    w.run_observers().unwrap();
    assert_eq!(w.get::<Seen>(quiet), Some(&Seen(99)));
}

/// Spawns, edits and removes components from parallel chunk jobs and records every observer
/// call. The log must not depend on the thread count.
fn observed_run(threads: usize) -> Vec<String> {
    let jobs = atlas_jobs::JobSystem::new(threads).unwrap();
    let mut w = World::new();
    let seen = log();
    let (on_add, on_remove, on_change) = (seen.clone(), seen.clone(), seen.clone());
    w.on_add::<Armor>(
        "armor_added",
        Access::new().reads::<Armor>(),
        move |ctx, e| {
            let v = ctx.get::<Armor>(e)?.map_or(0, |x| x.0);
            push(&on_add, format!("add {} {v}", e.index()));
            Ok(())
        },
    );
    w.on_remove::<Hp>("hp_removed", Access::new(), move |_, e, hp| {
        push(&on_remove, format!("remove {} {}", e.index(), hp.0));
        Ok(())
    });
    w.on_change::<Hp>("hp_changed", Access::new().reads::<Hp>(), move |ctx, e| {
        let v = ctx.get::<Hp>(e)?.map_or(0, |x| x.0);
        push(&on_change, format!("change {} {v}", e.index()));
        Ok(())
    });
    let spawned = w.spawn_batch((0..10_000_u32).map(|i| (Hp(i),))).unwrap();
    w.run_observers().unwrap();
    w.advance_tick();
    for tick in 0..3_u32 {
        let commands = w
            .par_for_each_chunk_commands::<(&mut Hp,)>(&jobs, |entities, (hp,), commands| {
                for (e, h) in entities.iter().zip(hp.iter_mut()) {
                    commands.set_origin(*e);
                    h.0 = h.0.wrapping_mul(3).wrapping_add(tick);
                    match h.0 % 7 {
                        0 => commands.insert(*e, Armor(h.0)),
                        1 => commands.remove::<Hp>(*e),
                        2 => commands.despawn(*e),
                        _ => {}
                    }
                }
            })
            .unwrap();
        commands.apply(&mut w);
        w.run_observers().unwrap();
        w.advance_tick();
    }
    assert_eq!(spawned.len(), 10_000);
    lines(&seen)
}

#[test]
fn observers_run_in_the_same_order_at_1_2_4_8_threads() {
    let reference = observed_run(1);
    assert!(reference.iter().any(|l| l.starts_with("add ")));
    assert!(reference.iter().any(|l| l.starts_with("remove ")));
    assert!(reference.iter().any(|l| l.starts_with("change ")));
    for threads in [2, 4, 8] {
        assert_eq!(observed_run(threads), reference, "{threads} threads");
    }
}

#[test]
fn observer_access_is_declared_and_checked() {
    let mut w = World::new();
    let outcome = log();
    let sink = outcome.clone();
    w.on_add::<Hp>("reader", Access::new().reads::<Hp>(), move |ctx, e| {
        let read = ctx.get::<Hp>(e).is_ok();
        let write = ctx.get_mut::<Hp>(e).map(|_| ()).map_err(|x| x.to_string());
        let other = ctx.get::<Armor>(e).map(|_| ()).map_err(|x| x.to_string());
        let query = ctx
            .for_each::<(&Armor,)>(|_, _| {})
            .map_err(|x| x.to_string());
        push(&sink, format!("{read} {write:?} {other:?} {query:?}"));
        Ok(())
    });
    w.spawn((Hp(1), Armor(1))).unwrap();
    w.run_observers().unwrap();
    let got = lines(&outcome);
    assert_eq!(got.len(), 1);
    assert!(got[0].starts_with("true Err("), "{}", got[0]);
    assert_eq!(got[0].matches("ATL-ECS-0006").count(), 3, "{}", got[0]);
    // The access is visible to a scheduler.
    let accesses = w.observer_accesses();
    assert_eq!(accesses.len(), 1);
    assert_eq!(accesses[0].0, "reader");
    // An observer error is returned and the other observers still run.
    w.on_add::<Armor>("fails", Access::new(), |_, _| {
        Err(AtlasError::InvalidArgument("boom".into()))
    });
    let after = log();
    let sink = after.clone();
    w.on_add::<Armor>("after", Access::new(), move |_, e| {
        push(&sink, e.index().to_string());
        Ok(())
    });
    w.advance_tick();
    w.spawn((Armor(2),)).unwrap();
    assert!(w.run_observers().is_err());
    assert_eq!(lines(&after), vec!["1".to_owned()]);
}

#[test]
fn a_world_without_observers_keeps_no_events() {
    let mut w = World::new();
    let e = w.spawn((Hp(1),)).unwrap();
    w.remove::<Hp>(e);
    w.despawn(e);
    assert_eq!(w.pending_observer_events(), 0);
    w.run_observers().unwrap();
}

#[test]
fn observers_see_the_tick_count_pending_triggers_and_skip_their_own_writes() {
    let mut w = World::new();
    w.set_tick(5);
    let seen = log();
    let sink = seen.clone();
    w.on_change::<Hp>("bump", Access::new().writes::<Hp>(), move |ctx, e| {
        push(&sink, format!("{} {}", e.index(), ctx.tick()));
        if let Some(hp) = ctx.get_mut::<Hp>(e)? {
            hp.0 += 1;
        }
        Ok(())
    });
    w.on_add::<Armor>("armor", Access::new(), |_, _| Ok(()));
    w.on_remove::<Hp>("gone", Access::new(), |_, _, _| Ok(()));
    let a = w.spawn((Hp(1), Armor(1))).unwrap();
    w.spawn((Armor(2),)).unwrap();
    assert!(w.remove::<Hp>(a));
    // Two adds of `Armor` and one removed `Hp`.
    assert_eq!(w.pending_observer_events(), 3);
    let b = w.spawn((Hp(7),)).unwrap();
    w.run_observers().unwrap();
    assert_eq!(w.pending_observer_events(), 0);
    assert_eq!(lines(&seen), vec![format!("{} 5", b.index())]);
    // The observer wrote `Hp` at tick 5; a second run in the same tick does not see it.
    w.run_observers().unwrap();
    assert_eq!(lines(&seen).len(), 1);
    assert_eq!(w.get::<Hp>(b), Some(&Hp(8)));
}
