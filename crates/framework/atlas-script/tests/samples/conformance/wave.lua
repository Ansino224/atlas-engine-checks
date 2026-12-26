-- The same numbers in every language and with any number of threads.
access = { reads = { "Drift" }, writes = { "Place" } }
function tick(e)
    local d, p = e.Drift, e.Place
    p.x = p.x + d.x * dt()
    p.y = math.sin(p.x) * d.y
    p.count = p.count + 1
end
