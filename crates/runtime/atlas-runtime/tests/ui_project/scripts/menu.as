// The menu's Start button lifts every placed entity one metre and hides the menu; the HUD's
// Jump button (the input action `jump`) moves it one metre along x.
void tick(LocalTransform& transform) {
    if (ui_event("start")) {
        transform.translation.y += 1.0;
        ui_hide("menu");
    }
    if (action_pressed("jump")) {
        transform.translation.x += 1.0;
    }
}
