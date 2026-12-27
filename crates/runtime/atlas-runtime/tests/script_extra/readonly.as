// Declares the transform read-only, then writes it: refused at load.
void tick(const LocalTransform& transform) {
    transform.translation.y = 1.0;
}
