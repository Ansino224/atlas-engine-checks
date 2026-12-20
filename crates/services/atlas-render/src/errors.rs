//! Error registry for the `RENDER` domain.

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    INVALID_MESH = "RENDER", 1, Content, Error, "Invalid mesh: {reason}", "Check that positions and normals have the same length, indices form whole triangles and stay in range, and values are finite.";
    UNKNOWN_MESH = "RENDER", 3, Usage, Error, "Draw item refers to mesh {mesh}, but only {count} mesh(es) were added", "Add the mesh to the renderer first and use the id it returned.";
    UNWRITTEN_READ = "RENDER", 4, Usage, Error, "Pass `{pass}` reads `{resource}`, but no pass writes it", "Add a pass that draws into the resource before it is read, or import it if it already has contents.";
    PASS_CYCLE = "RENDER", 5, Usage, Error, "The passes depend on each other in a cycle: {passes}", "Break the cycle: a pass cannot read what a later pass writes, unless the resource is a history texture.";
    CAPABILITY_MISSING = "RENDER", 6, Environment, Error, "Pass `{pass}` needs {needs}, which this device does not offer, and it has no usable fallback", "Declare a fallback pass with `fallback_of`, or do not use the pass on this device.";
    FALLBACK_MISMATCH = "RENDER", 7, Usage, Error, "Pass `{pass}` cannot stand in for `{primary}`: {reason}", "A fallback must write everything the pass it replaces writes and read nothing more.";
    DUPLICATE_PASS = "RENDER", 8, Usage, Error, "A pass named `{pass}` already exists", "Give each pass of a frame its own name.";
    BAD_RESOURCE = "RENDER", 9, Usage, Error, "Resource `{resource}` is not valid: {reason}", "Use 1, 2, 4 or 8 samples and sizes of at least one pixel.";
    SHADER_FILE = "RENDER", 10, Environment, Error, "Cannot read the shader file `{path}`: {reason}", "Check that the file exists and can be read; the watcher tries again on the next poll.";
    UNKNOWN_TEXTURE = "RENDER", 11, Usage, Error, "Draw item refers to texture {texture}, but only {count} texture(s) were added", "Add the texture to the renderer first and use the id it returned.";
    INVALID_TEXTURE = "RENDER", 12, Content, Error, "Invalid texture: {reason}", "A texture needs a width and a height of at least one pixel and exactly width * height * 4 bytes of RGBA data.";
    TOO_MANY_LIGHTS = "RENDER", 13, Content, Warning, "{count} point and spot lights reach the view and the forward light list holds {cap}: the {dropped} that matter least to the camera are not drawn", "Remove lights far from the view or shorten their range; the list keeps the brightest near the camera.";
    INVALID_MATERIAL = "RENDER", 14, Content, Error, "Invalid material: {reason}", "Keep metallic, roughness, occlusion strength and the base colour between 0 and 1, emission at 0 or more, and add every texture the material names before the material.";
    UNKNOWN_MATERIAL = "RENDER", 15, Usage, Error, "Draw item refers to material {material}, but only {count} material(s) were added", "Add the material to the renderer first and use the id it returned.";
    AA_DOWNGRADED = "RENDER", 16, Environment, Warning, "{what}: {requested} is not available here, {used} is used instead", "Choose a value the device and the engine have (render.aa.msaa_samples 4 works everywhere; smaa and taa are not written yet), or keep the fallback.";
    CASCADE_SETTING = "RENDER", 17, Usage, Warning, "The sun's shadow setting {what} = {requested} is out of range or inconsistent: {used} is used", "Keep render.shadow.directional.cascades from 1 to 4, first_far from 1 to 200 and below the distance, overlap from 0 to 0.5 and lambda from 0 to 1; render.shadow.contact.length from 0.01 to 2, steps from 4 to 64 and thickness from 0.005 to 1.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        atlas_core::validate_registry(super::REGISTRY).unwrap();
    }
}
