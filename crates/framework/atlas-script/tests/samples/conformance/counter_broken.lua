-- A version of the counter that does not compile.
access = { writes = { "Place" } }
calls = 0
function tick(e)
    calls = calls + 1
    e.Place.count = = calls -- fails here
end
