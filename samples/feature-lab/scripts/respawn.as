// World bounds (EP-6): the engine never removes a character that leaves the world; this script,
// which it carries, sends it back with `teleport` once it is under the kill height or outside the
// bounds of settings.atl. It keeps those limits again: a script cannot read the run's
// `OutOfBounds` list (L-runtime-36), so the values below must match `physics.kill_height` and
// `physics.bounds`.

/// The height under which it is sent back.
[export, unit("m"), group("World")]
double kill_height = -10.0;

/// How far from the middle it may go along x and z.
[export, range(0, 1000), unit("m")]
double edge = 60.0;

/// The height over which it is sent back.
[export, unit("m")]
double top = 40.0;

/// Where it comes back, a little above its standing height.
[export, unit("m"), group("Start")]
double start_x = 0.0;
/// Its height there.
[export, unit("m")]
double start_y = 0.95;
/// Its place along z.
[export, unit("m")]
double start_z = 0.0;

[behaviour]
void tick(const LocalTransform& transform) {
    double x = transform.translation.x;
    double y = transform.translation.y;
    double z = transform.translation.z;
    if (y < kill_height || y > top || abs(x) > edge || abs(z) > edge) {
        teleport(start_x, start_y, start_z);
    }
}
