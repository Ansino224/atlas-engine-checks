//! The `Mesh` component: an entity shows a model file of the project.

/// An entity drawn as the model in a project file (a glTF), with optional overrides of its
/// material. `Look` stays the built-in description of a primitive (a cuboid or sphere of one
/// colour); `Mesh` is for imported content.
///
/// In a scene document it is written as a struct, for example
/// `Mesh: { path: "models/tower.gltf", material: "materials/stone.material.atl" }`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh {
    /// The model file, relative to the project folder, `/` separated (`models/tower.gltf`).
    pub path: String,
    /// A picture file of the project that replaces the base-colour texture of every part;
    /// empty keeps the model's own. `view:<name>` is what the camera whose `CameraLayer` has
    /// that `target` draws, in the same frame.
    pub texture: String,
    /// Linear `r g b` or `r g b a` that replaces the base colour of every part; empty keeps the
    /// model's own.
    pub color: Vec<f32>,
    /// A `material` document of the project (`materials/stone.material.atl`) that replaces the
    /// material of every part, its base colour and texture included; empty keeps the model's
    /// own. `texture` and `color` go over it.
    pub material: String,
}
atlas_reflect::reflect!(Mesh: Persisted {
    path: String,
    texture: String,
    color: Vec<f32> [default(Vec::<f32>::new())],
    material: String [default(String::new())]
});
