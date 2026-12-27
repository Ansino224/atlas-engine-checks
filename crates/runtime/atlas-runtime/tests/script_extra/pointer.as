// Asks to hold the pointer on every tick and lifts each entity by 1 when the run answered that
// it holds it now, by 10 when the run says it is held.
void tick(LocalTransform& transform) {
    if (pointer_hold(true)) {
        transform.translation.y += 1.0;
    }
    if (pointer_held()) {
        transform.translation.y += 10.0;
    }
}
