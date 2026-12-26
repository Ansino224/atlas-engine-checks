// Moves every placed entity on the ground with the default input map's move_x (A/D) and
// move_y (S/W), at SPEED metres per second.
const double SPEED = 2.0;

void tick(LocalTransform& transform) {
    transform.translation.x += action_value("move_x") * SPEED * dt();
    transform.translation.z -= action_value("move_y") * SPEED * dt();
}
