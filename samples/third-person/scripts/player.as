// The player: `look_x` turns it about the vertical axis, so the character controller, which
// walks on `move` along the entity's own right and forward and jumps on `jump`, walks relative
// to where the follow camera looks. `scripts/camera.as` turns the camera by the same yaw, from
// the same action at the same rate.
//
// It also gives the locomotion graph its parameters. The script runs for the two entities with an
// Animator: the player (its `looping` is true), then its mannequin, a child whose transform
// stays as the scene placed it; both get the same parameters, so both hold the same pose.

// And it plays the sound asset of the feet: for each stride on the ground, and for a landing.

// Radians a second at a full `look_x`: a quarter turn a second.
const double TURN = 1.5707963267948966;
// Metres a second at a full stick, and the gravity in the air: the player's CharacterController.
const double SPEED = 4.0;
const double GRAVITY = 9.81;

// Metres of a stride: the walk clip takes two steps in 0.8 s at full speed.
const double STRIDE = 1.6;
// How loud and how fast a landing is, against a step.
const double LANDING_VOLUME = 1.25;
const double LANDING_PITCH = 0.75;

// The heading about the vertical axis, in radians (0 faces -z).
double yaw = 0.0;
// Where the last tick left the player, and how fast it was going up.
double last_x = 0.0;
double last_y = 0.0;
double last_z = 0.0;
double rise = 0.0;
// What the graph is given.
double speed = 0.0;
bool grounded = true;
bool jump = false;
// How far the player walked since its last step was heard.
double strode = 0.0;

// The square root of a number, by Newton's method (0 for less than a square millimetre).
double root(double value) {
    if (value < 0.000001) {
        return 0.0;
    }
    double guess = value < 1.0 ? 1.0 : value;
    for (int i = 0; i < 20; i++) {
        guess = (guess + value / guess) * 0.5;
    }
    return guess;
}

void tick(LocalTransform& transform, const Animator& animator) {
    if (animator.looping) {
        // Looking right (a positive `look_x`) turns right: a negative angle about +y.
        yaw -= action_value("look_x") * TURN * dt();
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
        double went = root(x * x + z * z) / dt();
        speed = root(asked_x * asked_x + asked_y * asked_y) * SPEED;
        if (went < speed) {
            speed = went;
        }

        // In the air, and only there, the gravity is all that changes the rise.
        double up = (transform.translation.y - last_y) / dt();
        double left = up - rise + GRAVITY * dt();
        bool was_grounded = grounded;
        grounded = left > 0.01 || left < -0.01;
        jump = grounded && action_pressed("jump");
        last_x = transform.translation.x;
        last_y = transform.translation.y;
        last_z = transform.translation.z;
        rise = up;

        if (grounded) {
            strode += speed * dt();
            if (!was_grounded) {
                strode = 0.0;
                uint64 landing = sound_play_at("sounds/footsteps.atl", last_x, last_y, last_z);
                sound_volume(landing, LANDING_VOLUME);
                sound_pitch(landing, LANDING_PITCH);
            } else if (strode >= STRIDE) {
                strode -= STRIDE;
                sound_play_at("sounds/footsteps.atl", last_x, last_y, last_z);
            }
        }
    }
    anim_set_float("speed", speed);
    anim_set_bool("grounded", grounded);
    if (jump) {
        anim_trigger("jump");
    }
}
