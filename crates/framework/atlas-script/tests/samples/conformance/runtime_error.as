// Divides by the count of the entity, which may be zero.
void tick(Place& p) {
    p.x = 7.0;
    p.count = 10 / p.count; // fails here
}
