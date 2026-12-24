// The next version of the counter: the same field, shown a hundred times larger.
int calls = 0;
void tick(Place& p) {
    calls += 1;
    p.count = calls * 100;
}
