// The menus: `pause` shows the pause menu and, pressed again in it, closes it; its buttons resume,
// save and load the slot `pause`, and open the options; the options' Back closes them. Back
// (`ui_back`) closes the top menu by itself (the engine hides the top modal screen), so the
// script only follows which one is open. Load before any save loads nothing: the slot has no
// save (`slot_exists`), so the note `nosave` shows under the menu until it closes. It runs once a
// tick (no components).

// Whether the pause menu shows, and the options over it.
bool paused = false;
bool options = false;

void close_options() {
    ui_hide("options");
    options = false;
}

void close_menu() {
    ui_hide("pause");
    ui_hide("nosave");
    paused = false;
}

void tick() {
    if (!paused) {
        if (action_pressed("pause")) {
            paused = ui_show("pause");
        }
        return;
    }
    if (action_pressed("ui_back")) {
        // The engine closed the top one before the tick.
        if (options) {
            options = false;
        } else {
            ui_hide("nosave");
            paused = false;
        }
        return;
    }
    if (options) {
        if (ui_event("back")) {
            close_options();
        }
        return;
    }
    if (ui_event("resume") || action_pressed("pause")) {
        close_menu();
    } else if (ui_event("options")) {
        ui_hide("nosave");
        options = ui_show("options");
    } else if (ui_event("save")) {
        save_slot("pause");
        close_menu();
    } else if (ui_event("load")) {
        bool loading = false;
        if (slot_exists("pause")) {
            loading = load_slot("pause");
        }
        if (loading) {
            close_menu();
        } else {
            ui_show("nosave");
        }
    }
}
