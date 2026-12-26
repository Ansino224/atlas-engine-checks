-- Builds a text out of numbers and reads it back, by bytes.
access = { writes = { "Place" } }
seen = "é" -- lang-ignore
function tick(e)
    local p = e.Place
    seen = seen .. p.count .. ";"
    p.count = #seen * 100 + (seen:find(";", 1, true) - 1) * 10
    if seen:sub(3, 3) == "0" and seen > "z" then
        p.count = p.count + 1
    end
end
