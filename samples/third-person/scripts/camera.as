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

/// How far from the player the camera stands.
[export, range(1, 20), step(0.1), unit("m"), group("Place")]
double distance = 6.708203932499369;

/// How far right of the player it stands, and looks, with shift lock on.
[export, range(-3, 3), step(0.1), unit("m")]
double shoulder = 1.5;

/// How steeply it looks down at the player; the player changes it.
[export, range(-1.5, 1.5), step(0.05), unit("rad"), group("Turning")]
double pitch = 0.4636476090008061;

/// The lowest it goes: under 0 it looks up.
[export, range(-1.5, 1.5), step(0.05), unit("rad"), advanced]
double pitch_low = -0.2;

/// The highest it goes: 1.57 is right above the player.
[export, range(-1.5, 1.5), step(0.05), unit("rad"), advanced]
double pitch_high = 1.3;

/// How fast a full right stick turns it; the same as in the player's script.
[export, range(0, 12), step(0.1), unit("rad/s")]
double turn = 1.5707963267948966;

double yaw = 0.0;
// Shift lock, as in `scripts/player.as`.
bool locked = false;

[behaviour]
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
    yaw -= action_value("look_x") * turn * dt() + action_value("mouse_x") * mouse;
    // Looking up (a positive value) lowers the camera.
    pitch -= action_value("look_y") * turn * dt() + action_value("mouse_y") * mouse;
    pitch = clamp(pitch, pitch_low, pitch_high);
    // Behind the heading: the heading faces (-sin, 0, -cos) of the yaw, its right (cos, 0, -sin).
    // The shoulder moves where the camera stands and where it looks alike, so the camera looks
    // along the heading.
    double flat = cos(pitch) * distance;
    double side = locked ? shoulder : 0.0;
    follow.offset.x = sin(yaw) * flat + cos(yaw) * side;
    follow.offset.y = sin(pitch) * distance;
    follow.offset.z = cos(yaw) * flat - sin(yaw) * side;
    follow.look_offset.x = cos(yaw) * side;
    follow.look_offset.y = 0.0;
    follow.look_offset.z = 0.0 - sin(yaw) * side;
}
