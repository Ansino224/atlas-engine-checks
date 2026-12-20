// Sends a follower back and forth across the wall: at its goal it takes the one opposite. The
// goal and the state are fields of PathFollower, so no call is needed.
void tick(PathFollower& follower) {
    if (follower.arrived) {
        follower.goal.x = -follower.goal.x;
    }
}
