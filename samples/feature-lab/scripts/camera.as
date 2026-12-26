// The follow camera, which leads: the mouse (`mouse_x`, `mouse_y`, in radians) and the right
// stick (`look_x`, `look_y`, a quarter turn a second at full tilt) orbit it about the player, yaw
// and pitch, at once. The mouse orbits only while the pointer is held: with shift lock on, or
// while `orbit` (the right mouse button) is down; a free pointer moves over the window and turns
// nothing. The engine's follow rig (`CameraFollow`) stands it at the player plus `offset` (only
// the player's own moves are eased) and looks at the player plus `look_offset`.
// `scripts/player.as` keeps the same yaw from the same actions (a script cannot read another
// entity yet) and turns the character to it while it walks. With shift lock on (`shift_lock`,
// ended by `pause`), the camera stands over the player's right shoulder and looks at a point
// beside the player by the same shoulder, so it looks along the heading and forward walks
// straight away from it.

// Radians a second at a full `look_x` or `look_y`, as in `scripts/player.as`.
const double TURN = 1.5707963267948966;
// How far from the player the camera stands, and its pitch at the start: 6 m behind, 3 m up.
const double DISTANCE = 6.708203932499369;
const double PITCH = 0.4636476090008061;
// The pitch it stays within: a little under level, and steeply from above.
const double LOW = -0.2;
const double HIGH = 1.3;
// How far right of the player the camera stands, and looks, with shift lock on.
const double SHOULDER = 1.5;

double yaw = 0.0;
double pitch = PITCH;
// Shift lock, as in `scripts/player.as`.
bool locked = false;

void tick(CameraFollow& follow) {
    if (action_pressed("shift_lock")) {
        locked = !locked;
    }
    if (action_pressed("pause")) {
        locked = false;
    }
    // The mouse turns the camera only while the pointer is held, as in `scripts/player.as`.
    double mouse = locked || action_value("orbit") > 0.0 ? 1.0 : 0.0;
    // Looking right (a positive value) turns right: a negative angle about +y.
    yaw -= action_value("look_x") * TURN * dt() + action_value("mouse_x") * mouse;
    // Looking up (a positive value) lowers the camera.
    pitch -= action_value("look_y") * TURN * dt() + action_value("mouse_y") * mouse;
    if (pitch < LOW) {
        pitch = LOW;
    }
    if (pitch > HIGH) {
        pitch = HIGH;
    }
    // Behind the heading: the heading faces (-sin, 0, -cos) of the yaw, its right (cos, 0, -sin).
    // The shoulder moves where the camera stands and where it looks alike, so the camera looks
    // along the heading.
    double flat = cos(pitch) * DISTANCE;
    double side = locked ? SHOULDER : 0.0;
    follow.offset.x = sin(yaw) * flat + cos(yaw) * side;
    follow.offset.y = sin(pitch) * DISTANCE;
    follow.offset.z = cos(yaw) * flat - sin(yaw) * side;
    follow.look_offset.x = cos(yaw) * side;
    follow.look_offset.y = 0.0;
    follow.look_offset.z = 0.0 - sin(yaw) * side;
}
