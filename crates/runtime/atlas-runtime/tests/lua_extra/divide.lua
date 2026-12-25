-- Divides an integer by zero on the entity that stands at x = 5.
access = { writes = { "LocalTransform" } }

function tick(e)
    local zero = 0
    local t = e.LocalTransform.translation
    if t.x == 5.0 then
        t.y = 1 // zero
    end
end
