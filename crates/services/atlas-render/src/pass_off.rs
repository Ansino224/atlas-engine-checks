//! The passes a frame can do without (runtime robustness RR-11): when the device refuses the
//! shader or the pipeline of one, it is left out of every frame, one warning says so
//! (`ATL-RENDER-0020`), and the rest of the frame is drawn. The pipelines of the lit meshes are
//! the ones a frame needs: their refusal is the error of the renderer.

use atlas_core::{err, AtlasError, Result};
use atlas_rhi::errors::{PIPELINE_FAILED, SHADER_INVALID};

use crate::errors::PASS_OFF;

/// The warnings of the passes that are off, until a host takes them.
#[derive(Debug, Default)]
pub(crate) struct PassesOff {
    warnings: Vec<AtlasError>,
}

impl PassesOff {
    /// What a pass was `made` with; `None`, with the warning that `pass` is off, when the device
    /// refused it.
    ///
    /// # Errors
    /// Any other error: it is not about the pass.
    pub(crate) fn optional<T>(&mut self, pass: &str, made: Result<T>) -> Result<Option<T>> {
        match made {
            Ok(made) => Ok(Some(made)),
            Err(error) if refused(&error) => {
                self.off(pass, &error);
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    /// Warns that `pass` is off because of `error`.
    pub(crate) fn off(&mut self, pass: &str, error: &AtlasError) {
        self.warnings
            .push(err!(PASS_OFF, pass = pass, reason = error));
    }

    /// The warnings not taken yet.
    pub(crate) fn take(&mut self) -> Vec<AtlasError> {
        std::mem::take(&mut self.warnings)
    }
}

/// Whether the device refused a shader or a pipeline.
pub(crate) fn refused(error: &AtlasError) -> bool {
    [PIPELINE_FAILED.code, SHADER_INVALID.code].contains(&error.code())
}
