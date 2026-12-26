//! Error registry for the `NAV` domain.

use atlas_core::define_errors;

define_errors! {
    REGISTRY;
    BAD_GRID = "NAV", 1, Content, Error, "The navigation grid is not valid: {reason}", "A grid has a finite origin, a finite cell size above zero, a width and a height of at least one cell, and one cost per cell (width times height, at most 4 294 967 294 cells).";
    OUT_OF_GRID = "NAV", 2, Usage, Error, "Cell ({x}, {z}) is outside the {width} by {height} grid", "Take cells from NavGrid::cell_of or keep x below the width and z below the height.";
    STALE_RESUME = "NAV", 3, Usage, Error, "The resume token does not belong to the search this scratch holds", "Resume a partial search with the same grid and the same Scratch, before that scratch starts another search.";
    BAD_BAKE = "NAV", 4, Content, Error, "The navigation grid cannot be baked: {reason}", "Give finite bounds with some volume, a cell size above zero, and an agent the character controller accepts: a radius and a skin above zero, a height above twice the radius, a step height from zero up and a slope below a right angle. Only a grid made by bake can be baked again.";
    NO_WALK = "NAV", 5, Content, Warning, "The path follower of {entity} cannot walk: {reason}", "A PathFollower walks an entity with a CharacterController (its up +Y) that stands inside a NavArea with a size and a cell size above zero. Once that is so it walks by itself.";
}

#[cfg(test)]
mod tests {
    #[test]
    fn registry_is_valid() {
        atlas_core::validate_registry(super::REGISTRY).unwrap();
    }
}
