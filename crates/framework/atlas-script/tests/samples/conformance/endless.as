// Never ends for an entity that drifts back.
void tick(const Drift& d, Place& p) {
    p.count += 1;
    int turns = 0;
    while (d.x < 0.0) {
        turns += 1;
    }
}
