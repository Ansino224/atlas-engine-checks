// Divides by zero on the entity that stands at x = 5.
void tick(LocalTransform& transform) {
    int zero = 0;
    if (transform.translation.x == 5.0) {
        transform.translation.y = double(1 / zero);
    }
}
