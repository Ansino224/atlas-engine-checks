// The same numbers in every language and with any number of threads.
void tick(const Drift& d, Place& p) {
    p.x += d.x * dt();
    p.y = sin(p.x) * d.y;
    p.count += 1;
}
