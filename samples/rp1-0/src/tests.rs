//! The project's tests (`atlas test` runs them through `cargo test`).

use std::collections::BTreeMap;
use std::path::Path;

use atlas_runtime::project::{run_project, LocalTransform, ProjectRun};

use crate::crowd::{setup, Agent, Crowd, Map, Tiles};

/// The project's folder.
fn project() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

/// Every scenario of `tests/` passes with the project's own setup (`atlas test --bless` records
/// the golden replays again).
#[test]
fn scenarios_pass() {
    let report = atlas_test::Harness::new(setup)
        .component::<Crowd>()
        .run_folder(project(), &atlas_test::Options::from_env());
    assert!(report.passed(), "{}", report.lines().join("\n"));
}

/// The tiles that can be reached from each other have the same number; a wall has none. Written
/// apart from the grid search: a flood over the four side neighbours of the map's text.
fn areas(rows: &[Vec<u8>]) -> BTreeMap<(usize, usize), usize> {
    let mut area = BTreeMap::new();
    for z in 0..rows.len() {
        for x in 0..rows[z].len() {
            let number = area.len();
            let mut open = vec![(x, z)];
            while let Some((x, z)) = open.pop() {
                if rows[z][x] != b'#' && !area.contains_key(&(x, z)) {
                    area.insert((x, z), number);
                    // The map has a wall all round.
                    open.extend([(x - 1, z), (x + 1, z), (x, z - 1), (x, z + 1)]);
                }
            }
        }
    }
    area
}

/// The tile under a place (the tiles are one metre, from the origin).
fn tile(place: &LocalTransform) -> (usize, usize) {
    let at = place.0.translation;
    (at.x as usize, at.z as usize)
}

/// Each time an agent counts a goal as reached it stood on that goal's tile, each time it counts
/// one as unreachable no way led there, and in the end every agent has settled every goal.
#[test]
fn agents_reach_goals_or_report_unreachable() {
    let mut run = run_project(project(), setup).expect("the project loads");
    run.step().expect("the first tick makes the world");
    let world = &run.host().sim().world;
    let (crowd, tiles) = world
        .iter_entities()
        .find_map(|e| {
            Some((
                world.get::<Crowd>(e)?.clone(),
                world.get::<Tiles>(e)?.clone(),
            ))
        })
        .expect("the scene has the world's data");
    let rows: Vec<Vec<u8>> = tiles.rows.iter().map(|r| r.clone().into_bytes()).collect();
    let areas = areas(&rows);
    let agents: Vec<_> = world
        .iter_entities()
        .filter(|e| world.contains::<Agent>(*e))
        .collect();
    assert_eq!(agents.len(), 1000);

    let state = |run: &ProjectRun, e| {
        let world = &run.host().sim().world;
        let agent = world.get::<Agent>(e).expect("an agent stays one");
        let place = world
            .get::<LocalTransform>(e)
            .expect("an agent has a place");
        let goal = (agent.goal.x as usize, agent.goal.z as usize);
        (agent.reached, agent.unreachable, goal, tile(place))
    };
    let mut before: Vec<_> = agents.iter().map(|&e| state(&run, e)).collect();
    let mut without_a_way = 0;
    while before.iter().any(|b| b.0 + b.1 < crowd.goals) {
        assert!(run.ticks() < 6000, "every agent settles its goals in time");
        run.step().expect("a tick");
        for (&e, old) in agents.iter().zip(&mut before) {
            let now = state(&run, e);
            let (_, _, goal, from) = *old;
            let on = areas.get(&now.3).expect("an agent is never in a wall");
            if now.0 > old.0 {
                assert_eq!(now.3, goal, "it stands on the goal it counts as reached");
            }
            if now.1 > old.1 {
                assert_ne!(on, &areas[&goal], "no way led from {from:?} to {goal:?}");
                without_a_way += 1;
            }
            assert!(now.0 + now.1 <= old.0 + old.1 + 1, "one goal at a time");
            *old = now;
        }
    }
    assert!(without_a_way > 0, "the closed room is a goal of someone");
    let reached: u32 = before.iter().map(|b| b.0).sum();
    assert_eq!(reached + without_a_way, 1000 * crowd.goals);
}

/// A map that cannot be a grid is refused with a sentence that says why.
#[test]
fn a_bad_map_is_refused() {
    let refused = |rows: &[&str]| {
        let rows = rows.iter().map(|r| (*r).to_owned()).collect();
        let map = Map::new(&Tiles { size: 1.0, rows });
        map.err().map(|e| e.to_string()).unwrap_or_default()
    };
    assert_eq!(refused(&["#.~"]), "");
    assert!(refused(&["...", ".."]).contains("row 1 has 2 tiles, not 3"));
    assert!(refused(&["..?"]).contains("`?` is not a tile"));
    assert!(refused(&["##"]).contains("no open tile"));
}
