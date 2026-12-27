//! The export to windows-arm64 (EXP-L): the next row of the table of targets. An arm64 program
//! does not run on this machine, so what is proved is what the file says, and the report says the
//! game was not run.

use atlas_project::{ExportTarget, Preset};

use crate::export::export_project_with;
use crate::export_tests::Rig;
use crate::shipped::{runner_place, target};

/// The machine number of arm64 executables.
const ARM64: u16 = 0xaa64;

/// A small Windows executable of arm64: the test image of x64 (also PE32+) with the machine of
/// arm64.
pub(crate) fn arm64_image() -> Vec<u8> {
    let mut bytes = crate::pe::tests::image("KERNEL32.dll");
    bytes[0x44..0x46].copy_from_slice(&ARM64.to_le_bytes());
    bytes
}

/// The rig with the arm64 runner in its place beside the engine's.
fn rig_with_arm64_runner() -> Rig {
    let rig = Rig::new();
    let arm64 = target(ExportTarget::WindowsArm64).unwrap();
    let runner = rig.scratch.path().join("engine").join(runner_place(arm64));
    std::fs::create_dir_all(runner.parent().unwrap()).unwrap();
    std::fs::write(runner, arm64_image()).unwrap();
    rig
}

fn arm64_preset(rig: &Rig) -> Preset {
    Preset {
        target: ExportTarget::WindowsArm64,
        ..rig.preset("dist")
    }
}

#[test]
fn an_arm64_export_has_its_machine_number() {
    let arm64 = target(ExportTarget::WindowsArm64).unwrap();
    assert_eq!(arm64.machine, ARM64);
    assert_eq!(arm64.triple, "aarch64-pc-windows-msvc");
    assert_eq!(
        runner_place(arm64),
        std::path::Path::new("runners/windows-arm64/atlas-runner.exe")
    );
    let rig = rig_with_arm64_runner();
    let report = export_project_with(&rig.project(), &arm64_preset(&rig), &rig.engine()).unwrap();
    assert_eq!(report.target, ExportTarget::WindowsArm64);
    let game = std::fs::read(rig.out("dist/fall.exe")).unwrap();
    let read = crate::pe::read(&game).unwrap();
    assert_eq!(read.machine, ARM64);
    // The libraries are the runner's: the export adds none.
    assert_eq!(
        read.libraries,
        crate::pe::read(&arm64_image()).unwrap().libraries
    );
    assert!(
        !crate::pe_resources::read(&game).unwrap().is_empty(),
        "icon, version and manifest"
    );
    assert_eq!(report.faults, Vec::<String>::new());
    // The x64 runner in the place of the arm64 one is refused before anything is written.
    let rig = Rig::new();
    let place = rig.scratch.path().join("engine").join(runner_place(arm64));
    std::fs::create_dir_all(place.parent().unwrap()).unwrap();
    std::fs::write(&place, crate::pe::tests::image("KERNEL32.dll")).unwrap();
    let error =
        export_project_with(&rig.project(), &arm64_preset(&rig), &rig.engine()).unwrap_err();
    assert_eq!(error.code().to_string(), "ATL-EXPORT-0002", "{error}");
    let text = error.to_string();
    assert!(text.contains("0x8664") && text.contains("0xaa64"), "{text}");
    assert!(!rig.out("dist").exists(), "nothing is written");
}

#[test]
fn the_report_says_arm64_was_not_run_here() {
    let rig = rig_with_arm64_runner();
    let report = export_project_with(&rig.project(), &arm64_preset(&rig), &rig.engine()).unwrap();
    let notes = report.notes();
    let not_run: Vec<&String> = notes
        .iter()
        .filter(|n| n.contains("windows-arm64") && n.contains("not run"))
        .collect();
    assert_eq!(not_run.len(), 1, "{notes:?}");
    assert!(not_run[0].starts_with("note:"), "{notes:?}");
    // A target run on its machine has no such note.
    let report = export_project_with(&rig.project(), &rig.preset("x64"), &rig.engine()).unwrap();
    assert!(
        !report.notes().iter().any(|n| n.contains("not run")),
        "{:?}",
        report.notes()
    );
}
