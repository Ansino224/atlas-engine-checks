// Goes round over the field and looks at the middle of it.

/// Metres from the middle of the field.
[export, range(20, 400), step(5), unit("m")]
double radius = 120.0;

/// Metres over the ground.
[export, range(5, 200), step(5), unit("m")]
double height = 45.0;

/// Seconds it takes to go round.
[export, range(5, 120), step(1), unit("s")]
double around = 40.0;

[export, hidden]
double angle = 0.0;

[behaviour]
void tick(LocalTransform& transform) {
    angle += 6.283185307179586 * dt() / around;
    transform.translation.x = sin(angle) * radius;
    transform.translation.y = height;
    transform.translation.z = cos(angle) * radius;
    // Turned to the middle about y, then down about its own x.
    double down = -atan2(height, radius) * 0.5;
    double yaw = angle * 0.5;
    transform.rotation.x = cos(yaw) * sin(down);
    transform.rotation.y = sin(yaw) * cos(down);
    transform.rotation.z = -sin(yaw) * sin(down);
    transform.rotation.w = cos(yaw) * cos(down);
}
