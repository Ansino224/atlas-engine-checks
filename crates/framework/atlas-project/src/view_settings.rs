//! The view settings of a project: which angle of a camera stays when the window is not at the
//! aspect the game was made for (`camera.fov_fit`, default `vertical`;
//! `camera.fov_reference_aspect`, default 16 by 9) and the range of aspects it supports, with
//! black bars outside it (`display.aspect_min`, `display.aspect_max`, default 0, no limit).
//!
//! ```text
//! //! atlas settings 1
//! { camera: { fov_fit: "fit" }, display: { aspect_min: 1.25, aspect_max: 2.4 } }
//! ```

use atlas_config::{Apply, Scope, Spec};
use atlas_core::{err, AtlasError, Result};
use atlas_reflect::Value;

use crate::errors::BAD_VIEW_SETTING;
use crate::render_settings::{number, one_of, section};
use crate::settings::parse_settings;

/// The section of the settings that holds the field of view fit.
const CAMERA: &str = "camera"; // fixed: the settings key prefix of the cameras of a game
/// The section of the settings that holds the range of aspects.
const DISPLAY: &str = "display"; // fixed: the settings key prefix of the window of a game
/// The narrowest aspect a setting may name.
const MIN_ASPECT: f64 = 0.1; // fixed: far past any screen; a smaller picture is no picture
/// The widest aspect a setting may name.
const MAX_ASPECT: f64 = 10.0; // fixed: far past any row of screens

/// The view settings of a project.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProjectView {
    /// One of [`ProjectView::FOV_FITS`].
    pub fov_fit: &'static str,
    /// The width over height the cameras' angles were chosen at.
    pub reference_aspect: f64,
    /// The narrowest picture, width over height; 0 is no limit.
    pub aspect_min: f64,
    /// The widest picture, width over height; 0 is no limit.
    pub aspect_max: f64,
}

impl Default for ProjectView {
    /// The vertical angle stays, and there are no bars.
    fn default() -> Self {
        Self {
            fov_fit: "vertical",
            reference_aspect: 16.0 / 9.0,
            aspect_min: 0.0,
            aspect_max: 0.0,
        }
    }
}

impl ProjectView {
    /// The names of `camera.fov_fit`.
    pub const FOV_FITS: [&'static str; 3] = ["vertical", "fit", "horizontal"]; // fixed: the fits of `atlas_camera::FovFit`

    /// What the catalogue says of the view settings.
    pub(crate) fn specs() -> Vec<Spec> {
        let d = Self::default();
        let spec = |key: &'static str, default: atlas_config::Value, doc: &'static str| {
            Spec::new(key, default)
                .scope(Scope::Presentation)
                .apply(Apply::Restart)
                .doc(doc)
        };
        vec![
            spec("camera.fov_fit", d.fov_fit.into(), "What a camera keeps when the window is not at `camera.fov_reference_aspect`: `vertical` its vertical angle, so a narrow window cuts the sides; `fit` the whole view, so a wide window shows more to the sides and a tall one more above and below; `horizontal` its width")
                .choices(&Self::FOV_FITS),
            spec("camera.fov_reference_aspect", d.reference_aspect.into(), "Width over height of the window the cameras' angles were chosen for")
                .range(MIN_ASPECT, MAX_ASPECT),
            spec("display.aspect_max", d.aspect_max.into(), "The widest picture of the game, width over height, from 0.1; a wider window has black bars at the sides; 0 is no limit")
                .range(0.0, MAX_ASPECT),
            spec("display.aspect_min", d.aspect_min.into(), "The narrowest picture of the game, width over height, from 0.1; a narrower window has black bars above and below; 0 is no limit")
                .range(0.0, MAX_ASPECT),
        ]
    }
}

/// The view settings of the settings text `text` (read from `file`): the defaults
/// ([`ProjectView::default`]) with each key that is set.
///
/// # Errors
/// The parse error of the settings document; `ATL-PROJECT-0051` naming the key when `camera` or
/// `display` is not a struct, the fit is not one of [`ProjectView::FOV_FITS`], an aspect is not a
/// number from 0.1 to 10 (a limit may be 0), or `display.aspect_max` is below
/// `display.aspect_min`.
pub fn view_settings_of(file: &str, text: &str) -> Result<ProjectView> {
    let bad = |key: &str, reason: &str| -> AtlasError {
        err!(BAD_VIEW_SETTING, key = key, file = file, reason = reason)
    };
    let mut out = ProjectView::default();
    let document = parse_settings(file, text)?;
    let aspect = |value: &Value| number(value).filter(|n| (MIN_ASPECT..=MAX_ASPECT).contains(n));
    if let Some(camera) = section(&document.value, CAMERA, CAMERA, &bad)? {
        if let Some(fit) = camera.field("fov_fit") {
            out.fov_fit = one_of(fit, &ProjectView::FOV_FITS).ok_or_else(|| {
                bad(
                    "camera.fov_fit",
                    "it must be `vertical`, `fit` or `horizontal`",
                )
            })?;
        }
        if let Some(reference) = camera.field("fov_reference_aspect") {
            out.reference_aspect = aspect(reference).ok_or_else(|| {
                bad(
                    "camera.fov_reference_aspect",
                    "it must be a number from 0.1 to 10",
                )
            })?;
        }
    }
    if let Some(display) = section(&document.value, DISPLAY, DISPLAY, &bad)? {
        let limit = |name: &str| match display.field(name) {
            None => Ok(0.0),
            Some(value) if number(value) == Some(0.0) => Ok(0.0),
            Some(value) => aspect(value).ok_or_else(|| {
                bad(
                    &format!("{DISPLAY}.{name}"),
                    "it must be 0 (no limit) or a number from 0.1 to 10",
                )
            }),
        };
        out.aspect_min = limit("aspect_min")?;
        out.aspect_max = limit("aspect_max")?;
        if out.aspect_max > 0.0 && out.aspect_max < out.aspect_min {
            return Err(bad(
                "display.aspect_max",
                "it must not be below `display.aspect_min`",
            ));
        }
    }
    Ok(out)
}
