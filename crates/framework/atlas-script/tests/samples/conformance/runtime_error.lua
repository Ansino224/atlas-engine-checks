-- Divides by the count of the entity, which may be zero.
access = { writes = { "Place" } }
function tick(e)
    e.Place.x = 7.0
    e.Place.count = 10 // e.Place.count -- fails here
end
