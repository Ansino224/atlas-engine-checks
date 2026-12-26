// The Push button moves every placed entity one metre along x, once per press.
void tick(LocalTransform& transform) {
    if (ui_event("push")) {
        transform.translation.x += 1.0;
    }
}
