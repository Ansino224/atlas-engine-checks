// Keeps a count of its own from call to call.
int calls = 0;
void tick(Place& p) {
    calls += 1;
    p.count = calls;
}
