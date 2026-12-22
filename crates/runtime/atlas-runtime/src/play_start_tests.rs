//! How a run starts and how fast it goes (studio-ux-v2 PT-5): `--camera-at <eye> <target>`
//! places the scene's first camera (the one the director shows at the start) at the editor
//! camera before the first tick, and the `scale <percent>` control line changes the ticks a
//! controlled run makes per wall second, never the ticks themselves.

#![expect(clippy::unwrap_used, reason = "a test may unwrap")]

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use atlas_math::Vec3;
use atlas_reflect::reflect;
use atlas_scene::{LocalTransform, Parent};
use atlas_sim::System;

use crate::camera::CameraAt;
use crate::project::{run_project, Project, SceneId};
use crate::{parse_control, run_controlled, Control};

/// A temporary data project, removed on drop.
struct Folder(PathBuf);

impl Folder {
    fn new(scene: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "atlas-runtime-camera-at-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        std::fs::write(
            dir.join("project.atl"),
            "//! atlas project 1\n{ name: \"demo\", engine_api: \"0.1..0.2\", trust: \"full\", \
             entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n",
        )
        .unwrap();
        std::fs::write(dir.join("settings.atl"), "//! atlas settings 1\n{}\n").unwrap();
        std::fs::write(dir.join("scenes/main.atl"), scene).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Two cameras: the one shown first (priority 2) hangs under a moved rig.
const SCENE: &str = "//! atlas scene 1
{
  entities: [
    { id: \"ent_lower\", transform: { position: [9.0, 9.0, 9.0] }, Camera: { priority: 1, fov_y: 60.0, near: 0.1, far: 100.0, ortho_height: 0.0 } },
    { id: \"ent_holder\", transform: { position: [10.0, 0.0, 0.0] } },
    { id: \"ent_maincam\", transform: { position: [0.0, 1.0, 5.0] }, Camera: { priority: 2, fov_y: 60.0, near: 0.1, far: 100.0, ortho_height: 0.0 } },
  ],
  relations: [ { kind: \"parent\", from: \"ent_maincam\", to: \"ent_holder\" } ],
}
";

fn close(a: Vec3, b: Vec3) -> bool {
    (a - b).length() < 1e-9
}

#[test]
fn play_from_here_places_the_camera() {
    let folder = Folder::new(SCENE);
    let mut run = run_project(folder.path(), |_| {}).unwrap();
    let eye = Vec3::new(3.0, 4.0, 5.0);
    let at = CameraAt::new(eye, Vec3::ZERO).unwrap();
    assert_eq!(
        run.place_camera(&at).unwrap().as_deref(),
        Some("ent_maincam"),
        "the camera the director shows first, not the first by id"
    );
    run.step().unwrap();
    let live = run.active_camera().unwrap();
    assert!(close(live.position, eye), "{:?}", live.position);
    let forward = live.rotation * Vec3::NEG_Z;
    assert!(close(forward, (-eye).normalize()), "{forward:?}");
    let up = live.rotation * Vec3::Y;
    assert!(
        up.y > 0.0 && up.dot(forward).abs() < 1e-9,
        "no roll: {up:?}"
    );
    assert!(
        (live.rotation * Vec3::X).y.abs() < 1e-9,
        "the right axis stays level"
    );
    // The other camera keeps its place, and the rig its own.
    let places = run.places().unwrap();
    let place = |id: &str| places.iter().find(|(n, _)| n == id).unwrap().1;
    let at = |id: &str| Vec3::from_array(place(id));
    assert!(close(at("ent_lower"), Vec3::splat(9.0)));
    assert!(close(at("ent_holder"), Vec3::new(10.0, 0.0, 0.0)));
    assert!(close(at("ent_maincam"), eye), "{:?}", at("ent_maincam"));
}

#[test]
fn play_from_here_places_a_camera_whose_parent_is_off() {
    let folder = Folder::new(SCENE);
    // Its parent is off, and then the transform of its parent.
    for transform in [false, true] {
        let mut run = run_project(folder.path(), |_| {}).unwrap();
        // The parent has a world matrix, which it keeps when its transform is turned off.
        run.step().unwrap();
        let world = &mut run.host.sim_mut().world;
        let mut found = Vec::new();
        world
            .for_each::<(&SceneId,)>(|entity, (id,)| found.push((id.0.clone(), entity)))
            .unwrap();
        let find = |id: &str| found.iter().find(|(name, _)| name == id).unwrap().1;
        assert!(if transform {
            world.set_enabled::<LocalTransform>(find("ent_holder"), false)
        } else {
            world.set_enabled::<Parent>(find("ent_maincam"), false)
        });
        let eye = Vec3::new(3.0, 4.0, 5.0);
        run.place_camera(&CameraAt::new(eye, Vec3::ZERO).unwrap())
            .unwrap();
        run.step().unwrap();
        let live = run.active_camera().unwrap();
        assert!(close(live.position, eye), "{:?}", live.position);
    }
}

#[test]
fn camera_at_looking_straight_down_keeps_a_valid_rotation() {
    let folder = Folder::new(SCENE);
    let mut run = run_project(folder.path(), |_| {}).unwrap();
    let eye = Vec3::new(0.0, 10.0, 0.0);
    run.place_camera(&CameraAt::new(eye, Vec3::ZERO).unwrap())
        .unwrap();
    run.step().unwrap();
    let live = run.active_camera().unwrap();
    assert!(live.rotation.is_normalized(), "{:?}", live.rotation);
    assert!(close(live.rotation * Vec3::NEG_Z, Vec3::NEG_Y));
}

#[test]
fn camera_at_reads_its_two_points_and_refuses_bad_ones() {
    let at = CameraAt::parse("3,4.5,-5", "0,0,0").unwrap();
    assert_eq!(at.eye, Vec3::new(3.0, 4.5, -5.0));
    assert_eq!(at.target, Vec3::ZERO);
    let [eye, target] = at.args();
    assert_eq!(
        CameraAt::parse(&eye, &target).unwrap(),
        at,
        "{eye} {target}"
    );
    let odd = CameraAt::new(Vec3::new(0.1, 1e-7, -1.0 / 3.0), Vec3::ONE).unwrap();
    let [eye, target] = odd.args();
    assert_eq!(
        CameraAt::parse(&eye, &target).unwrap(),
        odd,
        "exact round trip"
    );
    for (eye, target) in [
        ("1,2", "0,0,0"),
        ("1,2,3,4", "0,0,0"),
        ("a,b,c", "0,0,0"),
        ("NaN,0,0", "0,0,0"),
        ("inf,0,0", "0,0,0"),
        ("1,1,1", "1,1,1"),
        ("", "0,0,0"),
    ] {
        assert!(CameraAt::parse(eye, target).is_err(), "{eye} {target}");
    }
    let args = |extra: &[&str]| {
        let mut all = vec!["p".to_owned()];
        all.extend(extra.iter().map(|s| (*s).to_owned()));
        crate::parse_run_args(&all)
    };
    assert_eq!(
        args(&["--camera-at", "3,4.5,-5", "0,0,0"])
            .unwrap()
            .camera_at,
        Some(at)
    );
    assert_eq!(args(&[]).unwrap().camera_at, None);
    assert!(args(&["--camera-at", "3,4,5"]).is_err());
    assert!(args(&["--camera-at", "3,4,5", "--control"]).is_err());
    assert!(args(&["--camera-at", "1,1,1", "1,1,1"]).is_err());
}

#[test]
fn a_run_places_the_camera_before_the_first_tick() {
    let folder = Folder::new(SCENE);
    let mut lines = Vec::new();
    let args: Vec<String> = [
        folder.path().to_str().unwrap(),
        "--frames",
        "1",
        "--places",
        "--camera-at",
        "3,4,5",
        "0,0,0",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    let code = crate::run_main(&args, |_| {}, &mut || None, &mut |_| {}, &mut |l| {
        lines.push(l);
    });
    assert_eq!(code, 0, "{lines:?}");
    assert!(
        lines.contains(&"atlas run: place ent_maincam 3 4 5".to_owned()),
        "{lines:?}"
    );
}

#[test]
fn play_from_here_without_a_camera_is_a_warning_and_runs() {
    let folder = Folder::new(
        "//! atlas scene 1\n{ entities: [ { id: \"ent_alone\", transform: { position: [0.0, 0.0, 0.0] } } ] }\n",
    );
    let mut run = run_project(folder.path(), |_| {}).unwrap();
    let at = CameraAt::new(Vec3::ONE, Vec3::ZERO).unwrap();
    assert_eq!(run.place_camera(&at).unwrap(), None);
    let mut lines = Vec::new();
    let args: Vec<String> = [
        folder.path().to_str().unwrap(),
        "--frames",
        "2",
        "--camera-at",
        "1,1,1",
        "0,0,0",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    let code = crate::run_main(&args, |_| {}, &mut || None, &mut |_| {}, &mut |l| {
        lines.push(l);
    });
    assert_eq!(code, 0, "{lines:?}");
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("atlas run: warning: ") && l.contains("camera")),
        "{lines:?}"
    );
}

/// Moves its entity along x at `speed` units per second (so a tick of another length would
/// change the hash).
#[derive(Clone, Debug, Default, PartialEq)]
struct Drift {
    speed: f64,
}
reflect!(Drift { speed: f64 });

fn drift(project: &mut Project) {
    project.register::<Drift>();
    project.add(System::new("drift", |ctx| {
        let dt = ctx.dt;
        ctx.world
            .for_each::<(&Drift, &mut LocalTransform)>(|_, (drift, local)| {
                local.0.translation.x += drift.speed * dt;
            })
    }));
}

const MOVING: &str = "//! atlas scene 1
{ entities: [ { id: \"ent_mover\", transform: { position: [1.0, 0.0, 0.0] }, Drift: { speed: 3.0 } } ] }
";

/// A controlled run of [`MOVING`] up to `limit` ticks: `script` offers a control line before
/// each loop (none once it runs out). Returns the ticks, the lines and the waits (a wait is a
/// sixtieth of a second of the wall at the runner's pacing).
fn scripted(limit: u64, script: &[Option<Control>]) -> (u64, Vec<String>, u32) {
    let folder = Folder::new(MOVING);
    let run = run_project(folder.path(), drift).unwrap();
    let mut queue: std::collections::VecDeque<Option<Control>> = script.iter().copied().collect();
    let waits = Cell::new(0);
    let mut lines = Vec::new();
    let report = run_controlled(
        run,
        Some(limit),
        &mut || queue.pop_front().flatten(),
        &mut |_| waits.set(waits.get() + 1),
        &mut |line| lines.push(line),
    )
    .unwrap();
    (report.ticks, lines, waits.get())
}

#[test]
fn time_scale_line_changes_ticks_per_second() {
    assert_eq!(parse_control("scale 200"), Some(Control::Scale(200)));
    assert_eq!(parse_control(" scale 10 \r"), Some(Control::Scale(10)));
    assert_eq!(parse_control("scale 400"), Some(Control::Scale(400)));
    for bad in [
        "scale 9",
        "scale 401",
        "scale",
        "scale 1.5",
        "scale -100",
        "scale 0",
        "scale 1 2",
        "Scale 100",
    ] {
        assert_eq!(parse_control(bad), None, "{bad}");
    }
    let (ticks, lines, waits) = scripted(120, &[]);
    assert_eq!((ticks, waits), (120, 120), "one tick per wait at 1x");
    assert!(!lines.iter().any(|l| l.contains("scale")), "{lines:?}");
    let (ticks, lines, waits) = scripted(120, &[Some(Control::Scale(200))]);
    assert_eq!((ticks, waits), (120, 60), "two ticks per wait at 2x");
    assert!(
        lines.iter().any(|l| l == "atlas run: scale 200 at tick 0"),
        "{lines:?}"
    );
    let (ticks, _, waits) = scripted(30, &[Some(Control::Scale(50))]);
    assert_eq!((ticks, waits), (30, 60), "one tick per two waits at 0.5x");
    let (ticks, _, waits) = scripted(3, &[Some(Control::Scale(10))]);
    assert_eq!((ticks, waits), (3, 30), "one tick per ten waits at 0.1x");
    let (ticks, _, waits) = scripted(9, &[Some(Control::Scale(400)), Some(Control::Scale(400))]);
    assert_eq!(
        (ticks, waits),
        (9, 3),
        "the limit holds inside a wait's ticks"
    );
    // A step while paused is one tick at any scale.
    let (ticks, _, _) = scripted(
        100,
        &[
            Some(Control::Scale(400)),
            Some(Control::Pause),
            Some(Control::Step),
            Some(Control::Stop),
        ],
    );
    assert_eq!(ticks, 5, "four ticks of the first wait, then one step");
}

#[test]
fn time_scale_keeps_the_world_hash() {
    let plain = scripted(90, &[]).1;
    let mut script = vec![Some(Control::Scale(400))];
    script.extend([None; 5]);
    script.push(Some(Control::Scale(25)));
    script.extend([None; 20]);
    script.push(Some(Control::Scale(150)));
    script.extend([None; 7]);
    script.push(Some(Control::Scale(10)));
    let scaled = scripted(90, &script).1;
    assert_eq!(
        plain.last(),
        scaled.last(),
        "same ticks, same dt, same world"
    );
    assert!(
        plain.last().unwrap().starts_with("atlas run: 90 ticks"),
        "{plain:?}"
    );
    let progress = |lines: &[String]| {
        lines
            .iter()
            .filter(|l| l.starts_with("atlas run: tick "))
            .cloned()
            .collect::<Vec<_>>()
    };
    assert_eq!(progress(&plain), progress(&scaled));
}
