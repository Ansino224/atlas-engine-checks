//! Perturbation: scheduling made deliberately awkward, to expose code that only works in the
//! order the scheduler usually happens to pick.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Mutex;

use crate::{JobSystem, Perturbation, TaskGraph};

fn systems() -> Vec<(&'static str, JobSystem)> {
    vec![
        ("none", JobSystem::new(4).unwrap()),
        (
            "reverse",
            JobSystem::with_perturbation(4, Perturbation::Reverse).unwrap(),
        ),
        (
            "delays",
            JobSystem::with_perturbation(4, Perturbation::Delays(7)).unwrap(),
        ),
    ]
}

#[test]
fn the_default_is_no_perturbation_and_the_system_reports_what_it_was_given() {
    assert_eq!(
        JobSystem::new(2).unwrap().perturbation(),
        Perturbation::None
    );
    assert_eq!(Perturbation::default(), Perturbation::None);
    let jobs = JobSystem::with_perturbation(3, Perturbation::Delays(9)).unwrap();
    assert_eq!(
        (jobs.threads(), jobs.perturbation()),
        (3, Perturbation::Delays(9))
    );
    assert!(JobSystem::with_perturbation(0, Perturbation::Reverse).is_err());
}

#[test]
fn on_one_thread_the_reverse_perturbation_visits_the_chunks_from_the_last() {
    let order = |p| {
        let jobs = JobSystem::with_perturbation(1, p).unwrap();
        let seen = Mutex::new(Vec::new());
        jobs.parallel_for(40, 10, |range| seen.lock().unwrap().push(range.start));
        seen.into_inner().unwrap()
    };
    assert_eq!(order(Perturbation::None), [0, 10, 20, 30]);
    assert_eq!(order(Perturbation::Reverse), [30, 20, 10, 0]);
}

#[test]
fn every_primitive_still_visits_every_item_exactly_once_under_every_perturbation() {
    for (name, jobs) in systems() {
        let hits: Vec<AtomicU8> = (0..500).map(|_| AtomicU8::new(0)).collect();
        jobs.parallel_for(500, 7, |range| {
            for i in range {
                hits[i].fetch_add(1, Ordering::Relaxed);
            }
        });
        assert!(
            hits.iter().all(|h| h.load(Ordering::Relaxed) == 1),
            "{name}: parallel_for"
        );

        let mut items: Vec<u32> = (0..500).collect();
        jobs.parallel_for_each_mut(&mut items, |x| *x += 1);
        assert!(
            items.iter().enumerate().all(|(i, x)| *x == i as u32 + 1),
            "{name}: for_each_mut"
        );

        let src: Vec<u32> = (0..500).collect();
        let mut dst = vec![0_u32; 500];
        jobs.parallel_map_into(&src, &mut dst, 13, |i, x| *x * 2 + i as u32);
        assert!(
            dst.iter().enumerate().all(|(i, x)| *x == i as u32 * 3),
            "{name}: map_into"
        );
    }
}

#[test]
fn results_that_are_defined_to_be_ordered_do_not_change_under_perturbation() {
    let reference = JobSystem::new(1).unwrap().parallel_reduce(
        1000,
        16,
        7_u64,
        |range| range.map(|i| i as u64).sum::<u64>(),
        |acc, part| acc.wrapping_mul(31).wrapping_add(part),
    );
    for (name, jobs) in systems() {
        let got = jobs.parallel_reduce(
            1000,
            16,
            7_u64,
            |range| range.map(|i| i as u64).sum::<u64>(),
            |acc, part| acc.wrapping_mul(31).wrapping_add(part),
        );
        assert_eq!(
            got, reference,
            "{name}: a non-associative fold keeps its order"
        );
    }
}

#[test]
fn a_task_graph_keeps_its_dependencies_under_every_perturbation() {
    for (name, jobs) in systems() {
        let log = Mutex::new(Vec::new());
        let mut g = TaskGraph::new();
        let a = g.add(|| log.lock().unwrap().push("a"), &[]);
        let b = g.add(|| log.lock().unwrap().push("b"), &[a]);
        let c = g.add(|| log.lock().unwrap().push("c"), &[a]);
        g.add(|| log.lock().unwrap().push("d"), &[b, c]);
        g.run(&jobs);
        let log = log.into_inner().unwrap();
        assert_eq!((log.len(), log[0], log[3]), (4, "a", "d"), "{name}");
    }
}

#[test]
fn on_one_thread_independent_tasks_start_in_reverse_order_when_perturbed() {
    let order = |p| {
        let jobs = JobSystem::with_perturbation(1, p).unwrap();
        let log = Mutex::new(Vec::new());
        let mut g = TaskGraph::new();
        for id in 0..4_u32 {
            let log = &log;
            g.add(move || log.lock().unwrap().push(id), &[]);
        }
        g.run(&jobs);
        log.into_inner().unwrap()
    };
    let normal = order(Perturbation::None);
    let reversed = order(Perturbation::Reverse);
    let mut back = reversed.clone();
    back.reverse();
    assert_eq!(normal, back, "{normal:?} against {reversed:?}");
    assert_ne!(normal, reversed);
}

#[test]
fn the_pause_before_a_unit_is_a_pure_function_of_the_seed_and_the_unit() {
    let p = Perturbation::Delays(42);
    assert_eq!(p.pause_micros(5), p.pause_micros(5));
    let spread: std::collections::BTreeSet<u64> = (0..200).map(|u| p.pause_micros(u)).collect();
    assert!(spread.len() > 20, "the pauses differ from unit to unit");
    assert!((0..200).all(|u| p.pause_micros(u) <= Perturbation::MAX_PAUSE_MICROS));
    let other = Perturbation::Delays(43);
    assert!(
        (0..200).any(|u| p.pause_micros(u) != other.pause_micros(u)),
        "another seed, other pauses"
    );
    assert_eq!(Perturbation::None.pause_micros(5), 0);
    assert_eq!(Perturbation::Reverse.pause_micros(5), 0);
}

#[test]
fn on_one_thread_for_each_mut_and_map_into_also_start_from_the_last_item() {
    let reverse = JobSystem::with_perturbation(1, Perturbation::Reverse).unwrap();
    let plain = JobSystem::new(1).unwrap();
    let map_order = |jobs: &JobSystem| {
        let seen = Mutex::new(Vec::new());
        let src: Vec<u32> = (0..40).collect();
        let mut dst = vec![0_u32; 40];
        jobs.parallel_map_into(&src, &mut dst, 10, |i, _| {
            if i % 10 == 0 {
                seen.lock().unwrap().push(i);
            }
            0
        });
        seen.into_inner().unwrap()
    };
    assert_eq!(map_order(&plain), [0, 10, 20, 30]);
    assert_eq!(map_order(&reverse), [30, 20, 10, 0]);
    let order = |jobs: &JobSystem| {
        let mut items: Vec<usize> = vec![0; 8];
        let counter = std::sync::atomic::AtomicUsize::new(1);
        jobs.parallel_for_each_mut(&mut items, |slot| {
            *slot = counter.fetch_add(1, Ordering::SeqCst);
        });
        items
    };
    assert_eq!(order(&plain), [1, 2, 3, 4, 5, 6, 7, 8]);
    assert_eq!(order(&reverse), [8, 7, 6, 5, 4, 3, 2, 1]);
}

#[test]
fn delays_really_wait_before_every_unit_of_every_primitive() {
    let p = Perturbation::Delays(5);
    let jobs = JobSystem::with_perturbation(1, p).unwrap();
    let pauses = |units: u64| (0..units).map(|u| p.pause_micros(u)).sum::<u64>();
    let at_least = |micros: u64| std::time::Duration::from_micros(micros);
    let timed = |f: &dyn Fn()| {
        let started = std::time::Instant::now();
        f();
        started.elapsed()
    };

    let spent = timed(&|| jobs.parallel_for(60, 1, |_| {}));
    assert!(spent >= at_least(pauses(60)), "parallel_for: {spent:?}");

    let spent = timed(&|| {
        let mut local = vec![0_u8; 60];
        jobs.parallel_for_each_mut(&mut local, |_| {});
    });
    assert!(
        spent >= at_least(pauses(60)),
        "parallel_for_each_mut: {spent:?}"
    );

    let src = vec![0_u8; 60];
    let spent = timed(&|| {
        let mut dst = vec![0_u8; 60];
        jobs.parallel_map_into(&src, &mut dst, 1, |_, _| 0);
    });
    assert!(
        spent >= at_least(pauses(60)),
        "parallel_map_into: {spent:?}"
    );

    let spent = timed(&|| {
        let _ = jobs.parallel_reduce(60, 1, 0_u8, |_| 0, u8::wrapping_add);
    });
    assert!(spent >= at_least(pauses(60)), "parallel_reduce: {spent:?}");

    let spent = timed(&|| {
        let mut g = TaskGraph::new();
        for _ in 0..30 {
            g.add(|| {}, &[]);
        }
        g.run(&jobs);
    });
    assert!(spent >= at_least(pauses(30)), "task graph: {spent:?}");
}
