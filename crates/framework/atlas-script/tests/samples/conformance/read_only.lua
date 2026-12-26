-- Writes a component it declares only to read.
access = { reads = { "Drift" }, writes = { "Place" } }
function tick(e)
    e.Place.count = e.Place.count + 1
    e.Drift.x = 9.0
end
