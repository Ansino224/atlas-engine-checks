//! Error registry for the `RHI` domain.

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    NO_ADAPTER = "RHI", 1, Environment, Error, "No graphics adapter is available: {reason}", "Install or update the graphics driver; headless tests can use a software adapter if the system provides one.";
    DEVICE_REQUEST_FAILED = "RHI", 2, Environment, Error, "The graphics device could not be created: {reason}", "The adapter does not support the features or limits Atlas requires.";
    SHADER_INVALID = "RHI", 3, Content, Error, "The shader `{label}` is not valid: {message}", "Fix the shader source at the reported location.";
    READBACK_FAILED = "RHI", 4, Environment, Error, "Reading back GPU memory failed: {reason}", "The GPU may have been lost; recreate the device.";
    VALIDATION = "RHI", 5, Bug, Error, "The graphics API reported a validation error: {message}", "This is an Atlas bug or an invalid resource description; report it with the message.";
    SURFACE_FAILED = "RHI", 6, Environment, Error, "The window surface failed: {reason}", "Recreate the surface; the window may have been destroyed or the display changed.";
    INVALID_SIZE = "RHI", 7, Usage, Error, "Invalid size {width}x{height} for `{what}`", "Sizes must be non-zero and within the device limits.";
    BAD_BINDING = "RHI", 8, Usage, Error, "Bad binding for `{what}`: {detail}", "Give one resource of the right kind for each binding of the layout, in order; sampled textures need the SAMPLED usage.";
    UNSUPPORTED = "RHI", 9, Usage, Error, "`{what}` is not supported: {detail}", "Use a supported value; the message names the limit.";
    DEVICE_LOST = "RHI", 10, Environment, Error, "The graphics device was lost: {reason}", "Atlas makes the device again by itself; when the run still ends, update or reinstall the graphics driver.";
    PIPELINE_FAILED = "RHI", 11, Environment, Error, "The pipeline `{label}` could not be made on this graphics device: {reason}", "Update the graphics driver. For a pipeline of your own, check that its shader, layouts and formats fit together.";
    // 12 and 13 are reserved by gpu-interface-v1 section 16.2.
    INVALID_INDIRECT = "RHI", 14, Usage, Error, "The indirect {what} is not valid: {detail}", "Use a buffer made with BufferUsage::INDIRECT, an offset that is a multiple of 4, and room after it for the arguments: 12 bytes for a dispatch, 16 for a draw, 20 for an indexed draw.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        atlas_core::validate_registry(super::REGISTRY).unwrap();
    }
}
