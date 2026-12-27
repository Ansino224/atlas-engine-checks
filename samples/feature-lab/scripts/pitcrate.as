// The bounds zone (EP-6): the crate pushed into the pit comes back to its place by the pit, so
// the zone can be tried again and again. The crate carries this script, which sends it back with
// `teleport`, which clears its speed. It catches the crate before the kill height of settings.atl
// (-6 m), because a body under the kill height is removed.

/// The height under which it is sent back.
[export, unit("m")]
double catch_height = -3.0;

/// Where it comes back.
[export, unit("m"), group("Home")]
double home_x = 0.0;
/// Its height there.
[export, unit("m")]
double home_y = 0.25;
/// Its place along z.
[export, unit("m")]
double home_z = 0.0;

[behaviour]
void tick(const LocalTransform& transform) {
    if (transform.translation.y < catch_height) {
        teleport(home_x, home_y, home_z);
    }
}
