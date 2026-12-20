// The follow camera: the engine's follow rig (`CameraFollow`) eases the camera towards the
// player plus `offset` and looks at the player; this script keeps the offset behind the player's
// heading. It turns by `look_x` at the rate of `scripts/player.as`, so both keep one yaw (a
// script cannot read another entity yet).

// Radians a second at a full `look_x`, as in `scripts/player.as`.
const double TURN = 1.5707963267948966;
// How far behind the player the camera stands, and how high.
const double DISTANCE = 6.0;
const double HEIGHT = 3.0;

double yaw = 0.0;

void tick(CameraFollow& follow) {
    yaw -= action_value("look_x") * TURN * dt();
    // Behind the heading: the heading faces (-sin, 0, -cos) of the yaw.
    follow.offset.x = sin(yaw) * DISTANCE;
    follow.offset.y = HEIGHT;
    follow.offset.z = cos(yaw) * DISTANCE;
}
