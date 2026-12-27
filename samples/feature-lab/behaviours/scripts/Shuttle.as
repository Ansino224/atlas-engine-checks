// Goes to and fro along x. Each entity that carries the behaviour has its own values, which the
// Inspector shows and edits; scripts/Glide.lua is the same behaviour in Lua.

/// Metres it goes in a second.
[export, range(0, 10), step(0.1), unit("m/s"), group("Way")]
double speed = 2.0;

/// How far it goes from its place in the scene, to each side.
[export, range(0.5, 8), step(0.5), unit("m")]
double reach = 4.0;

/// Whether it turns while it goes.
[export, group("Turn")]
bool turns = false;

/// How fast it turns.
[export, range(0, 12), step(0.1), unit("rad/s"), advanced]
double turn_speed = 3.0;

// Where it is on its way, which way it goes and how far it has turned: each entity has its own.
[export, hidden]
double at = 0.0;
[export, hidden]
double way = 1.0;
[export, hidden]
double angle = 0.0;

[behaviour]
void tick(LocalTransform& transform) {
    double from = at;
    at += way * speed * dt();
    if (at >= reach) {
        at = max(2.0 * reach - at, -reach);
        way = -1.0;
    } else if (at <= -reach) {
        at = min(-2.0 * reach - at, reach);
        way = 1.0;
    }
    transform.translation.x += at - from;
    if (turns) {
        angle += turn_speed * dt();
        transform.rotation.y = sin(angle * 0.5);
        transform.rotation.w = cos(angle * 0.5);
    }
}
