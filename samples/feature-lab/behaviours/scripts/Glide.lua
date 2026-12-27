-- Goes to and fro, as scripts/Shuttle.as does in AngelScript, along the axis its text names.
-- Each entity that carries the behaviour has its own values, which the Inspector shows and edits.
access = { writes = { "LocalTransform" } }

--- Metres it goes in a second.
---@range 0 10
---@step 0.1
---@unit m/s
---@group Way
export.speed = 2.0

--- How far it goes from its place in the scene, to each side.
---@range 0.5 8
---@step 0.5
---@unit m
export.reach = 4.0

--- The axis it goes along: x, y or z.
export.axis = "x"

--- Whether it turns while it goes.
---@group Turn
export.turns = false

--- How fast it turns.
---@range 0 12
---@step 0.1
---@unit rad/s
---@advanced
export.turn_speed = 3.0

-- Where it is on its way, which way it goes and how far it has turned: each entity has its own.
---@hidden
export.at = 0.0
---@hidden
export.way = 1.0
---@hidden
export.angle = 0.0

---@behaviour
function tick(e)
    local from = export.at
    local at = from + export.way * export.speed * dt()
    if at >= export.reach then
        at = math.max(2.0 * export.reach - at, -export.reach)
        export.way = -1.0
    elseif at <= -export.reach then
        at = math.min(-2.0 * export.reach - at, export.reach)
        export.way = 1.0
    end
    export.at = at
    local place = e.LocalTransform.translation
    place[export.axis] = place[export.axis] + at - from
    if export.turns then
        export.angle = export.angle + export.turn_speed * dt()
        e.LocalTransform.rotation.y = math.sin(export.angle * 0.5)
        e.LocalTransform.rotation.w = math.cos(export.angle * 0.5)
    end
end
