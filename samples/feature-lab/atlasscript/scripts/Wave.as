// The row of scripts/columns.ats in AngelScript, as a behaviour: each column keeps its own time.

const double HEIGHT = 1.0;
const double BEAT = 2.0;
const double DELAY = 1.0 / 12.0;
const double FIRST = -3.0;
const double DOWN = 1.0;

[export, hidden]
double time = 0.0;

// From 0 to 1 and back in a beat, slow at both ends.
double swing(double seconds) {
    double part = seconds < 0.0 ? seconds + BEAT : seconds;
    part = part / BEAT * 2.0;
    double up = part > 1.0 ? 2.0 - part : part;
    return up * up * (3.0 - 2.0 * up);
}

[behaviour]
void tick(LocalTransform& place) {
    time += dt();
    while (time >= BEAT) {
        time -= BEAT;
    }
    double up = swing(time - (place.translation.x - FIRST) * DELAY);
    place.translation.y = DOWN + HEIGHT * up;
}
