// The teleport zone (L-runtime-42): a player that steps on pad A (behind the start) is sent to
// 2 m before pad B, and one that steps on pad B to 2 m before pad A, with `teleport`, which
// moves the character's body at once and clears its speed. It runs for the one entity with a
// CharacterController and reads only its place (the pads are drawn only, with no sensor).

// The centres of the pads along x and z, and half their side.
const double A_X = 0.0;
const double A_Z = 4.0;
const double B_X = 12.0;
const double B_Z = 10.0;
const double HALF = 0.75;
// How far before a pad the player arrives, along -z, and the height of its centre.
const double BEFORE = 2.0;
const double STAND = 0.95;

// The distance between two numbers.
double apart(double a, double b) {
    return a > b ? a - b : b - a;
}

// Whether the place `px`, `pz` is over the pad centred at `x`, `z`.
bool on(double px, double pz, double x, double z) {
    return apart(px, x) <= HALF && apart(pz, z) <= HALF;
}

void tick(const LocalTransform& transform, const CharacterController& controller) {
    if (on(transform.translation.x, transform.translation.z, A_X, A_Z)) {
        teleport(B_X, STAND, B_Z - BEFORE);
    } else if (on(transform.translation.x, transform.translation.z, B_X, B_Z)) {
        teleport(A_X, STAND, A_Z - BEFORE);
    }
}
