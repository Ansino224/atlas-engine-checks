// World bounds (EP-6): the engine never removes the player when it leaves the world (it walked
// off the ground's edge); this script sends it back behind the start, on the ground past the
// platform's way, with `teleport` once it is under the kill height or outside the bounds of
// settings.atl. It runs for the one entity with a CharacterController and keeps the limits of
// the settings again here: a script cannot read the run's `OutOfBounds` list (L-runtime-36), so
// the numbers below must match `physics.kill_height` and `physics.bounds`.

const double KILL_HEIGHT = -10.0;
const double LOW_X = -60.0;
const double HIGH_X = 60.0;
const double HIGH_Y = 40.0;
const double LOW_Z = -60.0;
const double HIGH_Z = 60.0;
// Where the player comes back, a little above its standing height.
const double START_X = 0.0;
const double START_Y = 1.0;
const double START_Z = 8.5;

void tick(const LocalTransform& transform, const CharacterController& controller) {
    double x = transform.translation.x;
    double y = transform.translation.y;
    double z = transform.translation.z;
    bool outside = y < KILL_HEIGHT || y > HIGH_Y || x < LOW_X || x > HIGH_X || z < LOW_Z || z > HIGH_Z;
    if (outside) {
        teleport(START_X, START_Y, START_Z);
    }
}
