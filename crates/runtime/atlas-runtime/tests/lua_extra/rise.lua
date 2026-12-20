-- Lifts every placed entity at one metre per second, with no input. The sideways drift is a
-- sum over a table with string keys and the engine's sine: a different iteration order or
-- platform maths would change the world hash, not the places rounded to millimetres.
access = { writes = { "LocalTransform" } }

local weights <const> = { alpha = 0.25, beta = 0.5, gamma = 0.125, delta = 1.0, epsilon = 0.0625 }

function tick(e)
    local sum, order = 0.0, 1.0
    for _, w in pairs(weights) do
        sum = sum * 0.5 + w * order
        order = order + 1.0
    end
    local t = e.LocalTransform.translation
    t.y = t.y + dt()
    t.x = t.x + math.sin(sum + math.random()) * 1e-7
end
