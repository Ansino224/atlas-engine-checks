-- The second part of the sandbox (`prelude.lua`), with its locals in sight: the functions of
-- `string`, `table`, `utf8` and `math`, `load` and the calls of the engine.

local put = steps.f

-- The C `table.move` loops without a count; this one takes its steps.
function table.move(a1, f, e, t, a2)
    f, e, t = tointeger(f and f * 1), tointeger(e and e * 1), tointeger(t and t * 1)
    if f == nil or e == nil or t == nil then
        error("bad argument to 'move' (integers expected)", 2)
    end
    if a2 == nil then
        a2 = a1
    end
    if e >= f then
        if t > e or t <= f or not rawequal(a1, a2) then
            for i = 0, e - f do
                put("", a2, t + i, a1[f + i])
            end
        else
            for i = e - f, 0, -1 do
                put("", a2, t + i, a1[f + i])
            end
        end
    end
    return a2
end

function string.upper(s)
    local out = upper(s)
    if #out > FREE then
        pay(#out)
    end
    return out
end

function string.lower(s)
    local out = lower(s)
    if #out > FREE then
        pay(#out)
    end
    return out
end

function string.reverse(s)
    local out = reverse(s)
    if #out > FREE then
        pay(#out)
    end
    return out
end

function string.rep(s, n, sep)
    if type(n) ~= "number" or n > FEW then
        pay(size(n))
        pay((tonumber(n) or 0) * (size(s) + size(sep) + 1.0))
        return (rep(s, n, sep))
    end
    local out = rep(s, n, sep)
    if #out > FREE then
        pay(#out)
    end
    return out
end

function string.sub(s, i, j)
    i, j = i and i * 1, j and j * 1
    local out = sub(s, i, j)
    if #out > FREE then
        pay(#out)
    end
    return out
end

function string.byte(s, i, j)
    i, j = i and i * 1, j and j * 1
    if j ~= nil then
        pay(span(size(s), i, j) * ELEMENT)
    end
    return byte(s, i, j)
end

function string.pack(fmt, ...)
    local bytes, n, values = size(fmt), select("#", ...), nil
    for i = 1, n do
        local value = select(i, ...)
        bytes = bytes + size(value)
        if value ~= value then
            values = values or { ... }
            values[i] = NAN
        end
    end
    pay(bytes)
    local out = values and pack(fmt, unpack(values, 1, n)) or pack(fmt, ...)
    pay(#out) -- "c1000000" makes them of nothing
    return out
end

function string.packsize(fmt)
    pay(size(fmt))
    return (packsize(fmt))
end

local function read(from, ...)
    pay(select(-1, ...) - from)
    return ...
end

function string.unpack(fmt, s, pos)
    pay(size(fmt))
    pos = pos and pos * 1
    if size(s) <= FREE then
        return unpack_text(fmt, s, pos)
    end
    return read(#s - span(#s, pos), unpack_text(fmt, s, pos))
end

function _G.tonumber(v, base)
    if type(v) == "string" and #v > FREE then
        pay(#v)
    end
    if base == nil then
        return (tonumber(v))
    end
    return (tonumber(v, base * 1))
end

-- A text in a sum is read as a number by these.
local strings = getmetatable("")
for name, f in next_raw, strings do
    if type(f) == "function" then
        strings[name] = function(a, b)
            pay(size(a) + size(b))
            return f(a, b)
        end
    end
end

-- The number of values from i to j; a float, so that no pair of integers wraps.
local function count(i, j)
    return j - (i + 0.0) + 1
end

function table.concat(t, sep, i, j)
    i, j = i and i * 1, j and j * 1
    if type(t) == "table" then
        i, j = i or 1, j or #t
        if j - i > FEW then
            pay(count(i, j) * ELEMENT)
        end
    end
    local out = concat(t, sep, i, j)
    if #out > FREE then
        pay(#out)
    end
    return out
end

function table.unpack(t, i, j)
    i, j = i and i * 1 or 1, j and j * 1 or #t
    if j - i > FEW then
        pay(count(i, j) * ELEMENT)
    end
    return unpack(t, i, j)
end

-- A table with a metatable may answer another length each time it is asked, so what follows
-- moves its values here, where the turns count, and leaves only plain tables to C.
function table.insert(t, ...)
    if select("#", ...) == 1 then
        local at = #t + 1
        if watched[t] and (counts[t] or getmetatable(t) ~= nil) then
            put("", t, at, (...))
        else
            t[at] = ... -- the end of a list alone never fills a table
        end
        return
    end
    if select("#", ...) ~= 2 then
        error("wrong number of arguments to 'insert'", 2)
    end
    local at, value = ...
    at = at and at * 1
    if getmetatable(t) == nil then
        if #t > FEW then
            pay(count(at or 1, #t) * ELEMENT)
        end
        if counts[t] and value ~= nil then
            came(counts[t], #t + 1)
        end
        insert(t, at, value)
        return
    end
    local last = #t + 1
    at = tointeger(at)
    if at == nil or not ult(at - 1, last) then
        error("bad argument #2 to 'insert' (position out of bounds)", 2)
    end
    for i = last, at + 1, -1 do
        put("", t, i, t[i - 1])
    end
    put("", t, at, value)
end

function table.remove(t, at)
    at = at and at * 1
    if getmetatable(t) == nil or at == nil and type(t) ~= "table" then
        if at ~= nil and #t > FEW then
            pay(count(at or 1, #t) * ELEMENT)
        end
        local n = type(t) == "table" and #t or 0
        local out = remove(t, at)
        -- The end of a list alone never leaves a table full of other keys, so it is no mark.
        if n > 0 and counts[t] and rawget(t, n) == nil then
            went(counts[t], n)
        end
        return out
    end
    local last = #t
    at = tointeger(at or last)
    if at == nil or at ~= last and ult(last, at - 1) then
        error("bad argument #2 to 'remove' (position out of bounds)", 2)
    end
    local value = t[at]
    for i = at, last - 1 do
        put("", t, i, t[i + 1])
    end
    if at < last then
        at = last
    end
    put("", t, at, nil)
    return value
end

-- Lua's sort takes its pivots from the clock once a part of more than RUN values divides badly,
-- so the order of equal values, and how often `less` runs, would change from run to run. C
-- sorts runs of RUN values, and they are merged here.
local RUN = 128

local function merged(a, b, less)
    local out, i, j, x, y = {}, 1, 1, a[1], b[1]
    for k = 1, #a + #b do
        if y == nil or x ~= nil and not less(y, x) then
            i, out[k], x = i + 1, x, a[i + 1]
        else
            j, out[k], y = j + 1, y, b[j + 1]
        end
    end
    return out
end

local function sort_plain(t, less)
    local n = #t
    if n > FEW then
        pay(n * COMPARED * ELEMENT)
    end
    if less == nil then
        -- C compares the values of a run by itself.
        local bytes = 0
        for i = 1, n do
            local value = t[i]
            if type(value) == "string" then
                bytes = bytes + #value
            end
        end
        pay(bytes * COMPARED)
    end
    if n <= RUN then
        sort(t, less)
        return
    end
    local runs = {}
    for from = 1, n, RUN do
        local run = { unpack(t, from, min(from + RUN - 1, n)) }
        sort(run, less)
        runs[#runs + 1] = run
    end
    less = less or steps.lt
    while #runs > 1 do
        local longer = {}
        for i = 1, #runs, 2 do
            local a, b = runs[i], runs[i + 1]
            longer[#longer + 1] = b and merged(a, b, less) or a
        end
        runs = longer
    end
    move(runs[1], 1, n, 1, t)
end

function table.sort(t, less)
    if getmetatable(t) == nil then
        sort_plain(t, less)
        return
    end
    local plain, n = {}, #t
    for i = 1, n do
        plain[i] = t[i]
    end
    sort_plain(plain, less)
    for i = 1, n do
        put("", t, i, plain[i])
    end
end

function utf8.len(s, i, j, lax)
    i, j = i and i * 1, j and j * 1
    local n, at = len(s, i, j, lax)
    pay(n or at)
    if n then
        return n
    end
    return n, at
end

function utf8.codepoint(s, i, j, lax)
    i, j = i and i * 1, j and j * 1
    if j ~= nil then
        pay(span(size(s), i, j) * ELEMENT)
    end
    return codepoint(s, i, j, lax)
end

function utf8.offset(s, n, i)
    n, i = n and n * 1, i and i * 1
    local at = offset(s, n, i)
    if size(s) > FREE then
        local from = tointeger(i) or tointeger(n) > 0 and 1 or #s + 1
        if from < 0 then
            from = #s + from + 1
        end
        pay(at and max(at - from, from - at) or #s)
    end
    return at
end

function utf8.codes(s, lax)
    local step, text, zero = codes(s, lax)
    return function(text, at)
        local next_at, code = step(text, at)
        if size(text) > FREE then
            pay((next_at or #text) - at)
        end
        return next_at, code
    end, text, zero
end

-- Pays for the numbers that come as texts, where a function takes many.
local function pay_texts(...)
    local values = { ... }
    for i = 1, select("#", ...) do
        pay(size(values[i]))
    end
end

function string.char(...)
    pay_texts(...)
    return (char(...))
end

function utf8.char(...)
    pay_texts(...)
    return (codes_to_text(...))
end

function math.abs(x)
    return (abs(x and x * 1))
end

function math.ceil(x)
    return (ceil(x and x * 1))
end

function math.floor(x)
    return (floor(x and x * 1))
end

function math.fmod(a, b)
    return (fmod(a and a * 1, b and b * 1))
end

function math.modf(x)
    return modf(x and x * 1)
end

function math.tointeger(x)
    pay(size(x))
    return (tointeger(x))
end

function math.ult(a, b)
    return (ult(a and a * 1, b and b * 1))
end

-- Two numbers, the usual case, are compared here; a text and a NaN are not what they are times one.
function math.max(...)
    if select("#", ...) == 2 then
        local a, b = ...
        if a and b and a == a * 1 and b == b * 1 then
            return a < b and b or a
        end
    end
    pay_texts(...)
    return (max(...))
end

function math.min(...)
    if select("#", ...) == 2 then
        local a, b = ...
        if a and b and a == a * 1 and b == b * 1 then
            return b < a and b or a
        end
    end
    pay_texts(...)
    return (min(...))
end

-- Text only, checked and counted like the script itself.
function load(chunk, name, _, ...)
    if type(chunk) ~= "string" then
        error("load takes a string in the sandbox", 2)
    end
    pay(#chunk * ELEMENT + size(name)) -- a byte of a text costs about a step to compile
    if byte(chunk, 1) ~= 27 then
        check_text(chunk)
    end
    local made, why = load_raw(chunk, name, "t")
    if made == nil then
        return nil, why
    end
    -- A chunk without a name is called by its own text, not by the counted one.
    name, chunk = name or chunk, count_text(chunk)
    if select("#", ...) > 0 then
        made, why = load_raw(chunk, name, "t", (...))
    else
        made, why = load_raw(chunk, name, "t")
    end
    if made == nil then
        return nil, why
    end
    return (made(steps))
end

-- The host calls of a tick; the host fills them while a tick runs.
local function host_call(name)
    return function(...)
        local f = host[name]
        if f == nil then
            error(name .. "() is available only while tick runs", 2)
        end
        return f(...)
    end
end
for _, name in ipairs(names) do
    _G[name] = host_call(name)
end
