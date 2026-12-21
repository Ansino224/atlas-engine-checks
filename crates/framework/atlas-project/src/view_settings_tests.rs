//! The view settings of a project (`camera.*`, `display.*`).

#![expect(
    clippy::float_cmp,
    reason = "the numbers are read from text, not computed"
)]

use crate::settings::{check_section, settings_catalogue};
use crate::{view_settings_of, ProjectView};

fn of(body: &str) -> atlas_core::Result<ProjectView> {
    view_settings_of("settings.atl", &format!("//! atlas settings 1\n{body}\n"))
}

#[test]
fn a_project_without_view_settings_keeps_the_vertical_angle_and_has_no_bars() {
    let d = ProjectView::default();
    assert_eq!(d.fov_fit, "vertical");
    assert!((d.reference_aspect - 16.0 / 9.0).abs() < 1e-4);
    assert_eq!((d.aspect_min, d.aspect_max), (0.0, 0.0));
    for body in ["{}", "{ camera: { }, display: { } }"] {
        assert_eq!(of(body).unwrap(), d, "{body}");
    }
}

#[test]
fn view_settings_read_every_key() {
    let body = "{ camera: { fov_fit: \"fit\", fov_reference_aspect: 2 }, \
                display: { aspect_min: 1.25, aspect_max: 2.4 } }";
    let expected = ProjectView {
        fov_fit: "fit",
        reference_aspect: 2.0,
        aspect_min: 1.25,
        aspect_max: 2.4,
    };
    assert_eq!(of(body).unwrap(), expected);
    for name in ProjectView::FOV_FITS {
        let read = of(&format!("{{ camera: {{ fov_fit: \"{name}\" }} }}")).unwrap();
        assert_eq!(read.fov_fit, name);
    }
    // One end alone, both ends equal, and the limits themselves.
    for body in [
        "{ display: { aspect_min: 0, aspect_max: 0.0 } }",
        "{ display: { aspect_min: 1.5 } }",
        "{ display: { aspect_max: 0.5 } }",
        "{ display: { aspect_min: 1.5, aspect_max: 1.5 } }",
        "{ display: { aspect_min: 0.1, aspect_max: 10 } }",
        "{ camera: { fov_reference_aspect: 0.1 } }",
        "{ camera: { fov_reference_aspect: 10.0 } }",
    ] {
        of(body).unwrap();
    }
}

#[test]
fn a_bad_view_setting_names_its_key() {
    for (body, key) in [
        ("{ camera: 3 }", "camera"),
        ("{ display: [] }", "display"),
        ("{ camera: { fov_fit: \"wide\" } }", "camera.fov_fit"),
        ("{ camera: { fov_fit: 1 } }", "camera.fov_fit"),
        (
            "{ camera: { fov_reference_aspect: 0 } }",
            "camera.fov_reference_aspect",
        ),
        (
            "{ camera: { fov_reference_aspect: 10.1 } }",
            "camera.fov_reference_aspect",
        ),
        ("{ display: { aspect_min: -1 } }", "display.aspect_min"),
        ("{ display: { aspect_min: 0.05 } }", "display.aspect_min"),
        ("{ display: { aspect_max: 11 } }", "display.aspect_max"),
        ("{ display: { aspect_max: \"2\" } }", "display.aspect_max"),
        (
            "{ display: { aspect_min: 2.0, aspect_max: 1.5 } }",
            "display.aspect_max",
        ),
    ] {
        let error = of(body).unwrap_err();
        assert_eq!(error.code().to_string(), "ATL-PROJECT-0051", "{body}");
        let shown = error.to_string();
        assert!(shown.contains(&format!("`{key}`")), "{body}: {shown}");
        // The `settings.set` command refuses what a run refuses.
        let text = format!("//! atlas settings 1\n{body}\n");
        let refused = check_section("settings.atl", &text, key).unwrap_err();
        assert_eq!(refused.code().to_string(), "ATL-PROJECT-0051", "{body}");
    }
}

#[test]
fn the_catalogue_holds_the_view_settings_with_the_defaults_of_the_reader() {
    let page = settings_catalogue().unwrap().reference_markdown();
    let d = ProjectView::default();
    for (key, default) in [
        ("camera.fov_fit", d.fov_fit.to_owned()),
        (
            "camera.fov_reference_aspect",
            format!("{}", d.reference_aspect),
        ),
        ("display.aspect_min", format!("{}", d.aspect_min)),
        ("display.aspect_max", format!("{}", d.aspect_max)),
    ] {
        let line = page
            .lines()
            .find(|l| l.starts_with(&format!("| `{key}` |")));
        assert!(
            line.is_some_and(|l| l.contains(&default)),
            "{key}: {line:?}"
        );
    }
}
