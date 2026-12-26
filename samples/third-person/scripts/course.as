// The course: when the player's capsule reaches the finish zone before the wall (the box of
// `ent_finish1`, 4 m wide and 1 m deep at z = -9), the finish banner shows, once. It runs for
// the one entity with a CharacterController and reads only its place (a script cannot read the
// overlaps of a sensor yet).

// The finish zone: its centre along x and z, and half its width and depth.
const double ZONE_X = 0.0;
const double ZONE_Z = -9.0;
const double HALF_WIDTH = 2.0;
const double HALF_DEPTH = 0.5;

bool finished = false;

// The distance between two numbers.
double apart(double a, double b) {
    return a > b ? a - b : b - a;
}

void tick(const LocalTransform& transform, const CharacterController& controller) {
    if (finished) {
        return;
    }
    double reach = controller.radius;
    bool across = apart(transform.translation.x, ZONE_X) <= HALF_WIDTH + reach;
    bool along = apart(transform.translation.z, ZONE_Z) <= HALF_DEPTH + reach;
    if (across && along) {
        finished = ui_show("finish");
    }
}
