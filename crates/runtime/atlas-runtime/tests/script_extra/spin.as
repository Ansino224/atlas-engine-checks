// Turns every placed entity about the vertical axis each tick by composing its rotation with a
// half-degree turn written with rounded constants, as a script author would: the turn is not
// exactly unit, so without the runtime's repair the rotation shrinks a little every tick.
const double S = 0.0087;
const double C = 0.99996;

void tick(LocalTransform& transform) {
    double x = transform.rotation.x;
    double y = transform.rotation.y;
    double z = transform.rotation.z;
    double w = transform.rotation.w;
    transform.rotation.x = x * C - z * S;
    transform.rotation.y = w * S + y * C;
    transform.rotation.z = x * S + z * C;
    transform.rotation.w = w * C - y * S;
}
