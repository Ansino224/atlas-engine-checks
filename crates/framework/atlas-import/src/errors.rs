//! Error registry for the `IMPORT` domain.

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    BAD_SIGNATURE = "IMPORT", 1, Content, Error, "This is not a PNG file: {reason}", "Check that the file really is a PNG (it starts with the 8 bytes of the PNG signature) and was not saved under a wrong extension.";
    DAMAGED_PNG = "IMPORT", 2, Content, Error, "Cannot import this PNG: {reason}", "Re-export the image as an 8-bit RGBA PNG with uncompressed data; the reader refuses damaged, truncated and other encodings by design.";
    TOO_LARGE = "IMPORT", 3, Content, Error, "The image is {width}x{height} pixels, over the import limit of {limit} per side", "Scale the image down, or raise max_side in the settings document next to it.";
    NO_IMPORTER = "IMPORT", 4, Usage, Error, "No importer accepts the file `{file}`", "Use a file with an extension an importer accepts (png, jpg, jpeg, gltf, glb, wav, qoa and ogg).";
    BAD_SETTINGS = "IMPORT", 5, Content, Error, "The import settings `{file}` are invalid: {reason}", "Fix the document: it has the type import version 1 and may hold id, colour_space (srgb or linear), max_side (a positive whole number), max_size (0 or a whole number), unit_scale, sampler { filter, wrap_u, wrap_v, anisotropy 1 to 16 } and sound { gain_db, trim, fade_in, fade_out, loop, force_mono, load, encoding }, each once.";
    IO = "IMPORT", 6, Environment, Error, "Could not {action} `{path}`: {reason}", "Check that the folder is writable and has free space; the source file is unchanged.";
    DAMAGED_MODEL = "IMPORT", 7, Content, Error, "Cannot import this glTF model: {reason}", "Re-export the model as glTF 2.0 (.gltf or .glb) from the tool that made it, and open it in a glTF viewer to check it; the importer refuses damaged files by design.";
    MODEL_LIMIT = "IMPORT", 8, Content, Error, "The model is over an import limit: {what} is {value}, the limit is {limit}", "Split the model into several smaller files or simplify it; the limits are fixed by the importer to bound memory and time (see the module page of atlas-import).";
    MODEL_BOUNDS = "IMPORT", 9, Content, Error, "A buffer, view or accessor of the model reaches outside its data: {reason}", "Re-export the model; the file is damaged or was edited by hand, and the importer reads nothing that is not fully inside its buffer.";
    MODEL_NOT_FINITE = "IMPORT", 10, Content, Error, "The vertex data of {what} holds a NaN or an infinity", "Fix the geometry in the modelling tool (a zero scale or a failed modifier is the usual cause) and export the model again.";
    MODEL_EXTENSION = "IMPORT", 11, Content, Error, "The model requires the glTF extension `{extension}`, which the importer does not support", "Export the model without that extension (most exporters have an option for it); an extension the model only uses, not requires, is accepted.";
    MODEL_COMPRESSED = "IMPORT", 12, Content, Error, "The model uses mesh compression (`{extension}`), which the importer does not read", "Export the model without mesh compression (Draco or meshopt); the importer reads plain geometry only.";
    UNSAFE_REFERENCE = "IMPORT", 13, Content, Error, "A reference in the model leaves the project: {reason}", "Atlas never fetches from the network or reads outside the project: copy the file next to the model and refer to it with a relative path, or embed it (a .glb).";
    MISSING_DEPENDENCY = "IMPORT", 14, Content, Error, "The model refers to the file `{file}`, which is not in the project", "Copy the file next to the model under the name written in it, or export the model with its buffers and images embedded (a .glb).";
    MODEL_IGNORED = "IMPORT", 15, Content, Warning, "The importer ignored {what}: {detail}", "Morph targets, cameras and some extensions are not imported yet, and an image that cannot be decoded is left out (its material shows without that texture; re-save it as PNG or JPEG); the rest of the model imports and gains them later without re-exporting.";
    DAMAGED_JPEG = "IMPORT", 16, Content, Error, "Cannot import this JPEG: {reason}", "Re-save the image as a complete baseline or progressive JPEG, or as a PNG; the reader refuses damaged and cut-short files by design.";
    DAMAGED_SOUND = "IMPORT", 17, Content, Error, "Cannot import this sound: {reason}", "Export the sound again as WAV (PCM, float or IMA ADPCM), QOA or Ogg Vorbis, mono or stereo, at 8000 to 192000 Hz; the importer refuses damaged and cut files by design.";
    SKIN_JOINT = "IMPORT", 18, Content, Error, "Skin {skin} names the joint {joint}, which is not a node of the model", "Re-export the model with its armature; every joint of a skin must be a node of the same file.";
    SKIN_ATTRIBUTE = "IMPORT", 19, Content, Error, "The skin attribute {what} has an accessor of the wrong type: {reason}", "Export joint indices as four unsigned bytes or shorts per vertex and weights as four floats or normalised unsigned bytes or shorts, as glTF requires; most exporters do this by default.";
    ANIMATION_TARGET = "IMPORT", 20, Content, Error, "Channel {channel} of animation {animation} moves the node {node}, which the model does not have", "Re-export the animation together with the nodes it moves; a channel can only move a node of the same file.";
    UNKNOWN_ELEMENT = "IMPORT", 21, Content, Warning, "The model holds `{at}`, which the importer does not know, so it is left out", "The key is not part of glTF 2.0 or of an extension the importer reads; the rest of the model imports. Check the option of the exporter that wrote it, or keep the data under `extras` (custom properties).";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        atlas_core::validate_registry(super::REGISTRY).unwrap();
    }
}
