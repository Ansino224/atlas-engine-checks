// The sounds of the player: the sound asset of the feet for each stride on the ground and, lower
// and louder, for a landing, at the volume the options set (Quieter and Louder, a quarter at a
// time between silent and full). The player carries it, and it
// works out the speed and the ground as `scripts/player.as` does (a script cannot read another
// script's values).

/// How far it walks from one step that is heard to the next.
[export, range(0.2, 4), step(0.1), unit("m"), group("Steps")]
double stride = 1.6;

/// How loud a landing is, against a step.
[export, range(0, 2), step(0.05), group("Landing")]
double landing_volume = 1.25;

/// How high a landing sounds, against a step.
[export, range(0.25, 2), step(0.05)]
double landing_pitch = 0.75;

/// What one press of Quieter or Louder in the options changes.
[export, range(0.05, 1), step(0.05), group("Options"), advanced]
double volume_step = 0.25;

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

// Plays the feet at the player, at `loudness` times the volume of the options.
uint64 feet(double loudness) {
    uint64 sound = sound_play_at("sounds/footsteps.atl", last_x, last_y, last_z);
    if (loudness * volume != 1.0) {
        sound_volume(sound, loudness * volume);
    }
    return sound;
}

[behaviour]
void tick(const LocalTransform& transform, const CharacterController& controller) {
    if (ui_event("quieter")) {
        volume = max(volume - volume_step, 0.0);
    }
    if (ui_event("louder")) {
        volume = min(volume + volume_step, 1.0);
    }

    // The speed across the ground over the last tick, no more than the stick asks for.
    double x = transform.translation.x - last_x;
    double z = transform.translation.z - last_z;
    double asked_x = action_value("move_x");
    double asked_y = action_value("move_y");
    double went = sqrt(x * x + z * z) / dt();
    double speed = sqrt(asked_x * asked_x + asked_y * asked_y) * controller.speed;
    if (went < speed) {
        speed = went;
    }

    // In the air, and only there, the gravity is all that changes the rise (harder once the
    // player no longer rose in the last tick, as the controller pulls).
    double up = (transform.translation.y - last_y) / dt();
    double pull = rise > 0.0 ? controller.gravity : controller.gravity * controller.fall_multiplier;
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
            uint64 landing = feet(landing_volume);
            sound_pitch(landing, landing_pitch);
        } else if (strode >= stride) {
            strode -= stride;
            feet(1.0);
        }
    }
}
