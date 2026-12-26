// The sounds of the player: the sound asset of the feet for each stride on the ground and, lower
// and louder, for a landing, at the volume the options set (Quieter and Louder, a quarter at a
// time between silent and full). It runs for the one entity with a CharacterController, and
// works out the speed and the ground as `scripts/player.as` does (a script cannot read another
// script's values).

// Metres a second at a full stick, and the gravity in the air: the player's CharacterController.
const double SPEED = 4.0;
const double GRAVITY = 15.0;
// How many times the gravity pulls once the player no longer rises (`fall_multiplier`).
const double FALL_MULTIPLIER = 1.5;
// Metres of a stride: the walk clip takes two steps in 0.8 s at full speed.
const double STRIDE = 1.6;
// How loud and how fast a landing is, against a step.
const double LANDING_VOLUME = 1.25;
const double LANDING_PITCH = 0.75;
// What one press of Quieter or Louder changes.
const double VOLUME_STEP = 0.25;

// The volume of the options, 0 to 1.
double volume = 1.0;
// Where the last tick left the player, and how fast it was going up.
double last_x = 0.0;
double last_y = 0.0;
double last_z = 0.0;
double rise = 0.0;
bool grounded = true;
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

// Plays the feet at the player, at `loudness` times the volume of the options.
uint64 feet(double loudness) {
    uint64 sound = sound_play_at("sounds/footsteps.atl", last_x, last_y, last_z);
    if (loudness * volume != 1.0) {
        sound_volume(sound, loudness * volume);
    }
    return sound;
}

void tick(const LocalTransform& transform, const CharacterController& controller) {
    if (ui_event("quieter")) {
        volume = volume - VOLUME_STEP < 0.0 ? 0.0 : volume - VOLUME_STEP;
    }
    if (ui_event("louder")) {
        volume = volume + VOLUME_STEP > 1.0 ? 1.0 : volume + VOLUME_STEP;
    }

    // The speed across the ground over the last tick, no more than the stick asks for.
    double x = transform.translation.x - last_x;
    double z = transform.translation.z - last_z;
    double asked_x = action_value("move_x");
    double asked_y = action_value("move_y");
    double went = root(x * x + z * z) / dt();
    double speed = root(asked_x * asked_x + asked_y * asked_y) * SPEED;
    if (went < speed) {
        speed = went;
    }

    // In the air, and only there, the gravity is all that changes the rise (harder once the
    // player no longer rose in the last tick, as the controller pulls).
    double up = (transform.translation.y - last_y) / dt();
    double pull = rise > 0.0 ? GRAVITY : GRAVITY * FALL_MULTIPLIER;
    double left = up - rise + pull * dt();
    bool was_grounded = grounded;
    grounded = left > 0.01 || left < -0.01;
    last_x = transform.translation.x;
    last_y = transform.translation.y;
    last_z = transform.translation.z;
    rise = up;

    if (grounded) {
        strode += speed * dt();
        if (!was_grounded) {
            strode = 0.0;
            uint64 landing = feet(LANDING_VOLUME);
            sound_pitch(landing, LANDING_PITCH);
        } else if (strode >= STRIDE) {
            strode -= STRIDE;
            feet(1.0);
        }
    }
}
