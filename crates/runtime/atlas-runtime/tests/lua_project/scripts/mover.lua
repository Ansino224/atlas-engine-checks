-- Moves every placed entity on the ground with the default input map's move_x (A/D) and
-- move_y (S/W), at SPEED metres per second.
local SPEED = 2.0

access = { writes = { "LocalTransform" } }

function tick(e)
    local t = e.LocalTransform.translation
    t.x = t.x + action_value("move_x") * SPEED * dt()
    t.z = t.z - action_value("move_y") * SPEED * dt()
end
