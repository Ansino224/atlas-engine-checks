// Saves the slot `one` after the third tick, so a run of the game writes a save.
int runs = 0;

void tick() {
    runs += 1;
    if (runs == 3) { save_slot("one"); }
}
