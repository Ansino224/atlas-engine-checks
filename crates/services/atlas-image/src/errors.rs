//! Error registry for the `IMAGE` domain.

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    INVALID_IMAGE = "IMAGE", 1, Usage, Error, "Invalid image: {reason}", "Provide a non-zero size and exactly width x height x 4 bytes of RGBA data.";
    INVALID_PNG = "IMAGE", 2, Content, Error, "Cannot read this PNG: {reason}", "Only standard PNG files can be read; re-save the image as a complete, undamaged PNG.";
    SIZE_MISMATCH = "IMAGE", 3, Usage, Error, "The images differ in size: {expected} against {actual}", "Compare images of the same size.";
    REFERENCE_MISSING = "IMAGE", 4, Usage, Error, "There is no reference image `{name}` in {directory}", "Run the test once with ATLAS_UPDATE_REFERENCES=1 to create it, look at the image, and commit it.";
    REFERENCE_MISMATCH = "IMAGE", 5, Usage, Error, "Image `{name}` differs from its reference: PSNR {psnr} dB (needs {min_psnr}), SSIM {ssim} (needs {min_ssim}); wrote {actual} and {diff}", "Look at the two images; if the change is intended, update the reference with ATLAS_UPDATE_REFERENCES=1.";
    INVALID_DEFLATE = "IMAGE", 6, Content, Error, "Cannot inflate this data: {reason}", "The compressed stream is damaged, cut short or larger than the allowed output; read it again from its source.";
    INVALID_JPEG = "IMAGE", 7, Content, Error, "Cannot read this JPEG: {reason}", "Re-save the picture as a complete baseline or progressive JPEG (or as a PNG); damaged, cut-short and other kinds of JPEG are refused, not misread.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        atlas_core::validate_registry(super::REGISTRY).unwrap();
    }
}
