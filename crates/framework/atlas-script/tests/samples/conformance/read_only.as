// Writes a component it declares only to read.
void tick(const Drift& d, Place& p) {
    p.count += 1;
    d.x = 9.0;
}
