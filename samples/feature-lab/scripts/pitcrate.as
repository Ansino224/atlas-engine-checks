// The bounds zone (EP-6): the crate pushed into the pit comes back to its place by the pit, so
// the zone can be tried again and again. It runs for every entity with a RigidBody and acts only
// on one that has fallen into the pit, under the ground: it sends it back with `teleport`, which
// clears its speed. It catches the crate 3 m down, before the kill height of settings.atl
// (-6 m), because a body under the kill height is removed and a script cannot make a new one.

// The pit, along x and z, and how far under the ground a body is caught.
const double PIT_LOW_X = 3.0;
const double PIT_HIGH_X = 7.0;
const double PIT_LOW_Z = -2.0;
const double PIT_HIGH_Z = 2.0;
const double CATCH_Y = -3.0;
// Where the crate stands by the pit (ent_cratepit in scenes/lab.atl).
const double HOME_X = 2.0;
const double HOME_Y = 0.25;
const double HOME_Z = 0.0;

void tick(const LocalTransform& transform, const RigidBody& body) {
    double x = transform.translation.x;
    double y = transform.translation.y;
    double z = transform.translation.z;
    bool in_pit = x > PIT_LOW_X && x < PIT_HIGH_X && z > PIT_LOW_Z && z < PIT_HIGH_Z;
    if (in_pit && y < CATCH_Y) {
        teleport(HOME_X, HOME_Y, HOME_Z);
    }
}
