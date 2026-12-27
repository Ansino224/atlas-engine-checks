//! Error registry for the `DRAW` domain: a scene entity whose model or picture cannot be drawn.
//! A host with its own wording passes its own codes with the same arguments ([`crate::LoadCodes`]).

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    MODEL_LOAD = "DRAW", 1, Content, Error, "Entity `{entity}` cannot show the model `{path}`: {reason}", "Fix the `path` of its Mesh component (a glTF or picture file inside this project) or remove the component; it is drawn as a grey marker until then.";
    WRONG_FILE_KIND = "DRAW", 2, Content, Error, "The file `{path}` is {found}, not {wanted}", "Point the `path` of the Mesh component at a model file (glTF) and its `texture` at a picture file (PNG or JPEG).";
    BAD_ENVIRONMENT = "DRAW", 3, Content, Error, "The Environment of entity `{entity}` has a bad `{field}`: {reason}", "Give the field a valid value (colours are three numbers, exposure is sunlight, overcast, blender or indoor, tone_curve is none, reinhard, aces, neutral or agx), or remove the field to use its default.";
    BAD_LIGHT = "DRAW", 4, Content, Error, "The Light of entity {entity} has a bad {field}: {reason}", "Give the field a valid value (kind is point or spot, colour is three numbers of 0 or more, intensity is 0 or more, range is above 0, spot angles go 0 <= inner <= outer < 90) or remove it to use its default.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        atlas_core::validate_registry(super::REGISTRY).unwrap();
    }
}
