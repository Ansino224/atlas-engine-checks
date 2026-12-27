// Turns a kinematic body about y. The run moves a kinematic body to its transform every tick,
// and what stands on it is carried.

/// How fast it turns, to the left; under 0 to the right.
[export, range(-6, 6), step(0.1), unit("rad/s")]
double spin = 1.0;

[export, hidden]
double angle = 0.0;

[behaviour]
void tick(LocalTransform& transform) {
    angle += spin * dt();
    transform.rotation.x = 0.0;
    transform.rotation.y = sin(angle * 0.5);
    transform.rotation.z = 0.0;
    transform.rotation.w = cos(angle * 0.5);
}
