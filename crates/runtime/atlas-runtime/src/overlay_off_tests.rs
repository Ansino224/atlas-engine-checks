//! The debug overlay is off by default (a build without the feature `debug-overlay`): no overlay
//! code is compiled, and a window frame reads no overlay key.

use std::time::Duration;

use atlas_platform::{ButtonState, InputState, Key, PlatformEvent};

use crate::project::run_project;
use crate::{ProjectSource, ViewSource as _};

#[test]
fn overlay_off_by_default_costs_nothing() {
    const { assert!(!crate::DEBUG_OVERLAY, "this build has no overlay") };
    let manifest = include_str!("../Cargo.toml");
    let default = manifest
        .lines()
        .find(|l| l.starts_with("default = "))
        .unwrap();
    assert!(!default.contains("debug-overlay"), "{default}");
    // The toggle key does nothing: frames with F3 give the very views of frames without it.
    let dir =
        std::env::temp_dir().join(format!("atlas-runtime-overlay-off-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("scenes")).unwrap();
    std::fs::write(
        dir.join("project.atl"),
        "//! atlas project 1\n{ name: \"demo\", engine_api: \"0.1..0.2\", trust: \"full\", \
         entry_scene: \"scenes/main.atl\", settings: \"settings.atl\" }\n",
    )
    .unwrap();
    std::fs::write(dir.join("settings.atl"), "//! atlas settings 1\n{}\n").unwrap();
    std::fs::write(
        dir.join("scenes/main.atl"),
        "//! atlas scene 1\n{ entities: [ { id: \"ent_alpha1\", transform: { position: [1.0, 0.0, 0.0] } } ] }\n",
    )
    .unwrap();
    let views = |f3: bool| {
        let mut source = ProjectSource::new(run_project(&dir, |_| {}).unwrap()).unwrap();
        let mut raw = InputState::default();
        (0..6)
            .map(|frame| {
                raw.begin_frame();
                if f3 && frame % 2 == 0 {
                    raw.apply(&PlatformEvent::Key {
                        key: Key::F(3),
                        state: ButtonState::Pressed,
                        repeat: false,
                    });
                }
                source
                    .next_view(Duration::from_nanos(16_666_667), &raw)
                    .unwrap()
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(views(true), views(false));
    let _ = std::fs::remove_dir_all(&dir);
}
