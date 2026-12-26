//! The root motion component of a scene as data (AN-7, AN-8): [`RootMotion`] lets the animation
//! of an entity move and turn it (`atlas-runtime`, feature `anim`); the Studio edits it.
//!
//! ```text
//! { id: "ent_hero1", CharacterController: { .. },
//!   Animator: { skeleton: "models/hero.glb", clip: "", graph: "anims/hero.atl", .. },
//!   RootMotion: { states: "dodge, climb" } }
//! ```

/// The animation of the entity moves it: its `Animator`'s clip, or the states of its graph
/// named in `states`, through the `CharacterController` of the same entity. On an entity
/// without one the pose is left in place and nothing moves (a second model that follows).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RootMotion {
    /// The graph states that move the entity, separated by commas (empty: every state). A clip
    /// played without a graph always does.
    pub states: String,
}
atlas_reflect::reflect!(RootMotion: Persisted {
    states: String [default(String::new())]
});
