// The player, which follows the camera: its capsule keeps the camera's yaw (the same actions at
// the same rate as `scripts/camera.as`, since a script cannot read another entity yet), so the
// character controller, which walks on `move` along the entity's own right and forward and
// jumps on `jump`, walks where the camera looks from the first tick. What is drawn of it, the
// mannequin (a child), faces on its own: it keeps its facing while the player stands, so the
// camera orbits freely, and while the stick is pushed it turns to the camera's yaw, the short
// way, at most `face` radians a second. Q and E are not used: they are the game's.
//
// The pointer has two owners, and the script holds it hidden (`pointer_hold`) only while one of
// them wants it: shift lock (`shift_lock`, a toggle, ended by `pause`) and the orbit drag
// (`orbit`, the right mouse button, while it is down). The mouse turns the camera only then;
// when neither wants it, the pointer is let go at once, free and shown. Shift lock turns the
// mannequin to the camera's yaw at once, walking or not; the camera then stands over the right
// shoulder, looking along the heading. What the window answers changes nothing in the world, so
// a replay is the same with or without a window.
//
// It also gives the locomotion graph its parameters. Two entities carry it: the player, then its
// mannequin (`drawn`); both get the same parameters, so both hold the same pose. The feet are
// heard through `scripts/sounds.as`.

/// Whether this is what is drawn of the player and not the player.
[export]
bool drawn = false;

/// How fast a full right stick turns the camera; the same as in the camera's script.
[export, range(0, 12), step(0.1), unit("rad/s"), group("Turning")]
double turn = 1.5707963267948966;

/// How fast the drawn player turns to where it walks.
[export, range(0, 50), step(0.5), unit("rad/s")]
double face = 12.566370614359172;

const double PI = 3.141592653589793;
// Metres a second at a full stick, and the gravity in the air: the player's CharacterController.
const double SPEED = 4.0;
const double GRAVITY = 15.0;
// How many times the gravity pulls once the player no longer rises (`fall_multiplier`).
const double FALL_MULTIPLIER = 1.5;

// The camera's heading about the vertical axis, in radians (0 faces -z), and the mannequin's.
double yaw = 0.0;
double facing = 0.0;
// Where the last tick left the player, and how fast it was going up.
double last_x = 0.0;
double last_y = 0.0;
double last_z = 0.0;
double rise = 0.0;
// What the graph is given.
double speed = 0.0;
bool grounded = true;
bool jump = false;
// Shift lock is on, and the script holds the pointer.
bool locked = false;
bool held = false;

[behaviour]
void tick(LocalTransform& transform) {
    if (!drawn) {
        if (action_pressed("shift_lock")) {
            locked = !locked;
        }
        bool pause = action_pressed("pause");
        if (pause) {
            locked = false;
        }
        // Held while an owner wants it, let go as soon as none does.
        bool orbit = action_value("orbit") > 0.0;
        bool want = !pause && (locked || orbit);
        if (want != held) {
            pointer_hold(want);
            held = want;
        }
        // The mouse turns the camera only while the pointer is held, as in `scripts/camera.as`.
        double mouse = locked || orbit ? 1.0 : 0.0;
        // Looking right (a positive value) turns right: a negative angle about +y.
        yaw -= action_value("look_x") * turn * dt() + action_value("mouse_x") * mouse;
        transform.rotation.x = 0.0;
        transform.rotation.y = sin(yaw * 0.5);
        transform.rotation.z = 0.0;
        transform.rotation.w = cos(yaw * 0.5);

        // The speed across the ground over the last tick, no more than the stick asks for: a
        // player the platform carries stands, one against a wall does not walk.
        double x = transform.translation.x - last_x;
        double z = transform.translation.z - last_z;
        double asked_x = action_value("move_x");
        double asked_y = action_value("move_y");
        double went = sqrt(x * x + z * z) / dt();
        speed = sqrt(asked_x * asked_x + asked_y * asked_y) * SPEED;
        if (went < speed) {
            speed = went;
        }

        // The mannequin turns to the camera while the stick is pushed (at once with shift lock).
        if (locked) {
            facing = yaw;
        } else if (asked_x != 0.0 || asked_y != 0.0) {
            double rest = yaw - facing;
            while (rest > PI) {
                rest -= 2.0 * PI;
            }
            while (rest < -PI) {
                rest += 2.0 * PI;
            }
            facing += clamp(rest, -face * dt(), face * dt());
        }

        // In the air, and only there, the gravity is all that changes the rise (harder once the
        // player no longer rose in the last tick, as the controller pulls).
        double up = (transform.translation.y - last_y) / dt();
        double pull = rise > 0.0 ? GRAVITY : GRAVITY * FALL_MULTIPLIER;
        double left = up - rise + pull * dt();
        grounded = left > 0.01 || left < -0.01;
        jump = grounded && action_pressed("jump");
        last_x = transform.translation.x;
        last_y = transform.translation.y;
        last_z = transform.translation.z;
        rise = up;
    } else {
        // The mannequin: its front (+z) turned to the facing under a capsule at the camera's yaw,
        // a half turn plus `facing - yaw` about +y (exactly as the scene placed it when the two
        // agree).
        double half = (facing - yaw) * 0.5;
        transform.rotation.x = 0.0;
        transform.rotation.y = cos(half);
        transform.rotation.z = 0.0;
        transform.rotation.w = 0.0 - sin(half);
    }
    anim_set_float("speed", speed);
    anim_set_bool("grounded", grounded);
    if (jump) {
        anim_trigger("jump");
    }
}
