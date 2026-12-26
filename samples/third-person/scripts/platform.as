// The moving platform: a kinematic body that goes from z = 6 to z = 2 in four seconds and back,
// for ever. The run moves a kinematic body to its transform every tick, and the character
// controller carries what stands on it. The platform is the one entity with `CollisionLayers`
// (it reports its contacts), which is how this script finds it.

const double FROM_Z = 6.0;
const double TO_Z = 2.0;
const double SECONDS = 4.0;

// How far along the way, 0 at FROM_Z and 1 at TO_Z, and the way it goes.
double along = 0.0;
double way = 1.0;

void tick(LocalTransform& transform, const CollisionLayers& layers) {
    along += way * dt() / SECONDS;
    if (along >= 1.0) {
        along = 2.0 - along;
        way = -1.0;
    }
    if (along <= 0.0) {
        along = -along;
        way = 1.0;
    }
    transform.translation.z = FROM_Z + (TO_Z - FROM_Z) * along;
}
