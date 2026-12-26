// The bounds zone (EP-6): the player is never removed when it leaves the world; this script
// sends it back to the start with `teleport` once it is under the kill height or outside the
// bounds of settings.atl. It runs for the one entity with a CharacterController and keeps the
// limits of the settings again here: a script cannot read the run's `OutOfBounds` list
// (L-runtime-36), so the numbers below must match `physics.kill_height` and `physics.bounds`.

const double KILL_HEIGHT = -6.0;
const double LOW_X = -40.0;
const double HIGH_X = 40.0;
const double HIGH_Y = 30.0;
const double LOW_Z = -40.0;
const double HIGH_Z = 40.0;
// Where the player starts, a little above its standing height.
const double START_X = 0.0;
const double START_Y = 0.95;
const double START_Z = 0.0;

void tick(const LocalTransform& transform, const CharacterController& controller) {
    double x = transform.translation.x;
    double y = transform.translation.y;
    double z = transform.translation.z;
    bool outside = y < KILL_HEIGHT || y > HIGH_Y || x < LOW_X || x > HIGH_X || z < LOW_Z || z > HIGH_Z;
    if (outside) {
        teleport(START_X, START_Y, START_Z);
    }
}
