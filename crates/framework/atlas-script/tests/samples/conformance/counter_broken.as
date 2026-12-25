// A version of the counter that does not compile.
int calls = 0;
void tick(Place& p) {
    calls += 1;
    p.count = = calls; // fails here
}
