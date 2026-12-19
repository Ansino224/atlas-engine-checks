//! Error registry for the `ANIM` domain.

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    BAD_SKELETON = "ANIM", 1, Content, Error, "The skeleton is not valid: {reason}", "Every bone names a parent that is another bone of the same skeleton, no bone is its own ancestor, and rest transforms and inverse bind matrices are finite.";
    TRACK_BONE = "ANIM", 2, Content, Error, "Track {track} moves bone {bone}, but the skeleton has {count} bones", "Import the clip with the skeleton it was made for; a track names a bone by its index in the skin.";
    TRACK_KEYS = "ANIM", 3, Content, Error, "Track {track} cannot be sampled: {reason}", "A track has at least one key, strictly increasing finite times, finite values and as many values as its keys need; a bone has at most one track per channel.";
    POSE_SIZE = "ANIM", 4, Usage, Error, "The pose has {got} bones but the skeleton or clip has {expected}", "Make the pose with Pose::new from the skeleton the clip was built for.";
    BAD_TIME = "ANIM", 5, Usage, Error, "The sample time {time} is not a finite number", "Pass a finite time in seconds; the time is clamped to the clip's keys.";
    BAD_BLEND = "ANIM", 6, Usage, Error, "The blend is not valid: {reason}", "Give each layer a finite weight of zero or more (an additive layer from zero to one) and each mask a weight from zero to one per bone of the skeleton.";
    NO_SKELETON = "ANIM", 7, Content, Error, "No skeleton to animate: {reason}", "Set the Animator's `skeleton` to the project path of a model with a skin (a glTF file with `skins`), such as `models/hero.glb`, and export the model with its armature.";
    NO_CLIP = "ANIM", 8, Content, Error, "No clip named `{clip}` in {model}; its clips are: {known}", "Set the Animator's `clip` to the name of one of the model's animations, as the model file names it.";
    BAD_SKIN = "ANIM", 9, Usage, Error, "The skin cannot be applied: {reason}", "Give every vertex a position, a normal, four joints and four weights (and a tangent when the mesh has tangents), and a palette with a matrix for every joint the mesh names.";
    BAD_GRAPH = "ANIM", 10, Content, Error, "The animation graph is not valid at `{path}`: {reason}", "Every name a graph uses is declared: a condition or a 1D blend names a parameter of the right kind, a transition names two states, a state names a clip of the model; numbers are finite, fades and exit times zero or more, and blend points strictly increasing.";
    BAD_PARAM = "ANIM", 11, Usage, Error, "The animation parameter `{name}` cannot be set: {reason}", "Set a parameter by the name and kind the graph document declares (`float`, `bool` or `trigger`), with a finite number for a float.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        atlas_core::validate_registry(super::REGISTRY).unwrap();
    }
}
