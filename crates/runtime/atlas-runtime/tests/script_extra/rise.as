// Lifts every placed entity at one metre per second, with no input.
void tick(LocalTransform& transform) {
    transform.translation.y += dt();
}
