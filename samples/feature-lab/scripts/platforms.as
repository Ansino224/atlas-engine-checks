// The platforms zone: two kinematic bodies with `CollisionLayers` (the component only they
// carry, which is how this script finds them). The one that reports its contacts goes along x
// between -6 and -12 in three seconds and back; the other, the turntable, turns about y at a
// quarter turn every two seconds. The run moves a kinematic body to its transform every tick,
// and what stands on it is carried. The tick runs once for each, so each keeps its own values.

const double FROM_X = -6.0;
const double TO_X = -12.0;
const double SECONDS = 3.0;
// Radians a second of the turntable.
const double SPIN = 0.7853981633974483;

// How far along the way, 0 at FROM_X and 1 at TO_X, and the way it goes.
double along = 0.0;
double way = 1.0;
// The turntable's angle about y.
double angle = 0.0;

void tick(LocalTransform& transform, const CollisionLayers& layers) {
    if (layers.contact_events) {
        along += way * dt() / SECONDS;
        if (along >= 1.0) {
            along = 2.0 - along;
            way = -1.0;
        }
        if (along <= 0.0) {
            along = -along;
            way = 1.0;
        }
        transform.translation.x = FROM_X + (TO_X - FROM_X) * along;
    } else {
        angle += SPIN * dt();
        transform.rotation.x = 0.0;
        transform.rotation.y = sin(angle * 0.5);
        transform.rotation.z = 0.0;
        transform.rotation.w = cos(angle * 0.5);
    }
}
