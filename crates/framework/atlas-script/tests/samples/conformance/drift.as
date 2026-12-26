// Moves an entity by its drift and counts the calls.
void tick(const Drift& d, Place& p) {
    p.x += d.x * dt();
    p.y += d.y * dt();
    p.count += 1;
}
