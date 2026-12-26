-- The next version of the counter: the same field, shown a hundred times larger.
access = { writes = { "Place" } }
calls = 0
function tick(e)
    calls = calls + 1
    e.Place.count = calls * 100
end
