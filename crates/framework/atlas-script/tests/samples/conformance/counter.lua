-- Keeps a count of its own from call to call.
access = { writes = { "Place" } }
calls = 0
function tick(e)
    calls = calls + 1
    e.Place.count = calls
end
