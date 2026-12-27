// Makes copies of the prefab `shuttle` one after the other, each a little further from it.

/// Seconds from one copy to the next.
[export, range(0.1, 10), step(0.1), unit("s")]
double pause = 1.0;

/// How many copies it makes.
[export, range(0, 6)]
int most = 3;

/// Metres from one copy to the next.
[export, range(0.5, 3), step(0.1), unit("m")]
double gap = 1.2;

[export, hidden]
double waited = 0.0;
[export, hidden]
int made = 0;

[behaviour]
void tick(const LocalTransform& transform) {
    waited += dt();
    if (made >= most || waited < pause) {
        return;
    }
    waited -= pause;
    made += 1;
    spawn("shuttle", transform.translation.x, transform.translation.y,
        transform.translation.z + gap * double(made));
}
