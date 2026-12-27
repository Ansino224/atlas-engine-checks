// Moves a kinematic body along x and back, for ever. The run moves a kinematic body to its
// transform every tick, and what stands on it is carried.

/// Where it starts.
[export, unit("m")]
double from_x = 0.0;

/// Where it turns back.
[export, unit("m")]
double to_x = 4.0;

/// How long it takes from one end to the other.
[export, range(0.5, 60), step(0.5), unit("s")]
double seconds = 3.0;

// How far along the way, 0 at from_x and 1 at to_x, and the way it goes.
[export, hidden]
double along = 0.0;
[export, hidden]
double way = 1.0;

[behaviour]
void tick(LocalTransform& transform) {
    along += way * dt() / seconds;
    if (along >= 1.0) {
        along = 2.0 - along;
        way = -1.0;
    }
    if (along <= 0.0) {
        along = -along;
        way = 1.0;
    }
    transform.translation.x = from_x + (to_x - from_x) * along;
}
