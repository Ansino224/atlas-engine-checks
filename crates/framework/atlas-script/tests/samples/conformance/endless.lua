-- Never ends for an entity that drifts back.
access = { reads = { "Drift" }, writes = { "Place" } }
function tick(e)
    e.Place.count = e.Place.count + 1
    local turns = 0
    while e.Drift.x < 0.0 do
        turns = turns + 1
    end
end
