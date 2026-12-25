-- The sandbox of atlas-script-lua, run once on every new state before the script
-- (ADR 0047, amendment of 2026-11-28, decision 3). It removes what reaches outside the script
-- or runs outside the instruction budget, and replaces what could show a memory address or
-- depend on the hash seed of the state, so the same script gives the same world every time.
local host, check_text, names, pay = ...

local type, error, select, rawget, rawequal = type, error, select, rawget, rawequal
local next_raw, tostring_raw, getmetatable = next, tostring, getmetatable
local setmetatable_raw, load_raw = setmetatable, load
local format_raw, gsub, find, byte = string.format, string.gsub, string.find, string.byte
local rep, upper, lower, reverse = string.rep, string.upper, string.lower, string.reverse
local sub, pack, packsize, unpack_text = string.sub, string.pack, string.packsize, string.unpack
local sort, unpack, concat = table.sort, table.unpack, table.concat
local insert, remove, move = table.insert, table.remove, table.move
local len, codepoint, offset, codes = utf8.len, utf8.codepoint, utf8.offset, utf8.codes
local tonumber = tonumber
local tointeger, ult, max, min = math.tointeger, math.ult, math.max, math.min

for _, name in ipairs({
    "collectgarbage", "coroutine", "debug", "dofile", "io", "loadfile", "os", "package",
    "pcall", "print", "require", "warn", "xpcall",
}) do
    _G[name] = nil
end
string.dump = nil

-- The C functions of Lua run without the instruction hook, so each that works by the length of
-- what it is given pays for it here (the list of the reviewed ones is in the tests, `work.rs`).
-- One call is bounded by the memory limit, so it may pay after its work; one whose work nothing
-- bounds pays before. Under FREE bytes the instructions of the call are enough.
local FREE = 256
local ELEMENT = 16 -- bytes: a step for each value a C function moves
local FEW = 64 -- values that cost no more than their call
local pay_raw = pay
local function pay(bytes)
    if bytes > FREE then
        pay_raw(bytes)
    end
end

local function size(v)
    return type(v) == "string" and #v or 0
end

-- The length of the part from i to j of n bytes, as the functions of `string` read i and j.
local function span(n, i, j)
    i, j = tointeger(i) or 1, tointeger(j) or n
    if i < 0 then
        i = n + i + 1
    end
    if j < 0 then
        j = n + j + 1
    end
    return min(max(j, 0), n) - max(i, 1) + 1
end

-- Iteration in key order: numbers ascending, then strings by bytes, then false and true. The
-- order of Lua's own `next` depends on a hash seed that changes with every state.
local rank = { number = 1, string = 2, boolean = 3 }

local function before(a, b)
    local ra, rb = rank[type(a)], rank[type(b)]
    if ra ~= rb then
        return ra < rb
    end
    if ra == 3 then
        return b and not a
    end
    return a < b
end

local function sorted_keys(t)
    local keys, n = {}, 0
    local k = next_raw(t)
    while k ~= nil do
        if rank[type(k)] == nil then
            error("iterating a table with a key of type " .. type(k) .. " is not deterministic", 3)
        end
        n = n + 1
        keys[n] = k
        k = next_raw(t, k)
    end
    sort(keys, before)
    return keys
end

function next(t, k)
    local keys = sorted_keys(t)
    local found = k == nil and 0 or nil
    for i = 1, #keys do
        if found == nil and rawequal(keys[i], k) then
            found = i
        end
    end
    if found == nil then
        error("invalid key to 'next'", 2)
    end
    local key = keys[found + 1]
    if key == nil then
        return nil
    end
    return key, rawget(t, key)
end

function pairs(t)
    local keys, i = sorted_keys(t), 0
    return function()
        i = i + 1
        local key = keys[i]
        if key ~= nil then
            return key, rawget(t, key)
        end
    end, t, nil
end

-- No addresses: a table, function, thread or userdata without `__tostring` prints as its type.
local opaque = { table = true, ["function"] = true, thread = true, userdata = true }

local function safe_tostring(v)
    if opaque[type(v)] then
        local mt = getmetatable(v)
        if type(mt) == "table" and rawget(mt, "__tostring") ~= nil then
            return tostring_raw(v)
        end
        return type(v)
    end
    return tostring_raw(v)
end
tostring = safe_tostring

function string.format(fmt, ...)
    if type(fmt) == "string" and #fmt > FREE then
        pay(#fmt)
    end
    if type(fmt) == "string" and find(gsub(fmt, "%%%%", ""), "%%[-+ #0-9.]*p") then
        error("string.format with %p shows an address, which is not deterministic", 2)
    end
    local n = select("#", ...)
    local args = { ... }
    for i = 1, n do
        local kind = type(args[i])
        if opaque[kind] then
            args[i] = safe_tostring(args[i])
            pay(#args[i])
        elseif kind == "string" and #args[i] > FREE then
            pay(#args[i])
        end
    end
    return format_raw(fmt, unpack(args, 1, n))
end

-- Finalizers run with the instruction hook off, so a finalizer that never ends would hang.
function setmetatable(t, mt)
    if type(mt) == "table" and rawget(mt, "__gc") ~= nil then
        error("a __gc finalizer is not allowed: finalizers run outside the instruction budget", 2)
    end
    return setmetatable_raw(t, mt)
end

-- The C `table.move` loops without the instruction hook; this one runs under the budget.
function table.move(a1, f, e, t, a2)
    f, e, t = tointeger(f), tointeger(e), tointeger(t)
    if f == nil or e == nil or t == nil then
        error("bad argument to 'move' (integers expected)", 2)
    end
    if a2 == nil then
        a2 = a1
    end
    if e >= f then
        if t > e or t <= f or not rawequal(a1, a2) then
            for i = 0, e - f do
                a2[t + i] = a1[f + i]
            end
        else
            for i = e - f, 0, -1 do
                a2[t + i] = a1[f + i]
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
    local out = sub(s, i, j)
    if #out > FREE then
        pay(#out)
    end
    return out
end

function string.byte(s, i, j)
    if j ~= nil then
        pay(span(size(s), i, j) * ELEMENT)
    end
    return byte(s, i, j)
end

function string.pack(fmt, ...)
    local bytes = size(fmt)
    for i = 1, select("#", ...) do
        bytes = bytes + size((select(i, ...)))
    end
    pay(bytes)
    local out = pack(fmt, ...)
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
    if size(s) <= FREE then
        return unpack_text(fmt, s, pos)
    end
    return read(#s - span(#s, pos), unpack_text(fmt, s, pos))
end

function _G.tonumber(v, base)
    if type(v) == "string" and #v > FREE then
        pay(#v)
    end
    return (tonumber(v, base))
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
    i, j = i or 1, j or #t
    if j - i > FEW then
        pay(count(i, j) * ELEMENT)
    end
    return unpack(t, i, j)
end

-- A table with a metatable may answer another length each time it is asked, so what follows
-- moves its values here, where the hook counts, and leaves only plain tables to C.
function table.insert(t, ...)
    if select("#", ...) == 1 then
        t[#t + 1] = ...
        return
    end
    if getmetatable(t) == nil then
        if #t > FEW then
            pay(count(tonumber((...)) or 1, #t) * ELEMENT)
        end
        insert(t, ...)
        return
    end
    local last, at, value = #t + 1, ...
    if select("#", ...) ~= 2 then
        error("wrong number of arguments to 'insert'", 2)
    end
    at = tointeger(at)
    if at == nil or not ult(at - 1, last) then
        error("bad argument #2 to 'insert' (position out of bounds)", 2)
    end
    for i = last, at + 1, -1 do
        t[i] = t[i - 1]
    end
    t[at] = value
end

function table.remove(t, at)
    if at == nil or getmetatable(t) == nil then
        if at ~= nil and #t > FEW then
            pay(count(tonumber(at) or 1, #t) * ELEMENT)
        end
        return (remove(t, at))
    end
    local last = #t
    at = tointeger(at)
    if at == nil or at ~= last and ult(last, at - 1) then
        error("bad argument #2 to 'remove' (position out of bounds)", 2)
    end
    local value = t[at]
    for i = at, last - 1 do
        t[i] = t[i + 1]
    end
    if at < last then
        at = last
    end
    t[at] = nil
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

local function smaller(a, b)
    return a < b
end

local function sort_plain(t, less)
    local n = #t
    if n > FEW then
        pay(n * 8 * ELEMENT) -- 8: the comparisons for each value of a run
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
    less = less or smaller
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
        t[i] = plain[i]
    end
end

function utf8.len(s, i, j, lax)
    local n, at = len(s, i, j, lax)
    pay(n or at)
    if n then
        return n
    end
    return n, at
end

function utf8.codepoint(s, i, j, lax)
    if j ~= nil then
        pay(span(size(s), i, j) * ELEMENT)
    end
    return codepoint(s, i, j, lax)
end

function utf8.offset(s, n, i)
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

-- Text only, checked like the script itself.
function load(chunk, name, _, ...)
    if type(chunk) ~= "string" then
        error("load takes a string in the sandbox", 2)
    end
    pay(#chunk * ELEMENT + size(name)) -- a byte of a text costs about an instruction to compile
    if byte(chunk, 1) ~= 27 then
        check_text(chunk)
    end
    if select("#", ...) > 0 then
        return load_raw(chunk, name, "t", ...)
    end
    return load_raw(chunk, name, "t")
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
