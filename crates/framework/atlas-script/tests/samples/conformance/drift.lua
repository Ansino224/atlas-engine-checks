-- Moves an entity by its drift and counts the calls.
access = { reads = { "Drift" }, writes = { "Place" } }
function tick(e)
    local d, p = e.Drift, e.Place
    p.x = p.x + d.x * dt()
    p.y = p.y + d.y * dt()
    p.count = p.count + 1
end
