-- The sandbox of atlas-script-lua, run once on every new state before the script
-- (ADR 0047, amendment of 2026-11-28, decision 3). It removes what reaches outside the script
-- or runs outside the budget of a call, and replaces what could show a memory address or
-- depend on the hash seed of the state, so the same script gives the same world every time.
local host, check_text, names, pay, steps, look, count_text, keys = ...

local type, error, select, rawget, rawequal = type, error, select, rawget, rawequal
local rawset_raw, tally, came, went, meta = rawset, keys.tally, keys.came, keys.went, keys.meta
local next_raw, tostring_raw, getmetatable = next, tostring, getmetatable
local setmetatable_raw, load_raw = setmetatable, load
local format_raw, gsub, find, byte = string.format, string.gsub, string.find, string.byte
local rep, upper, lower, reverse = string.rep, string.upper, string.lower, string.reverse
local sub, pack, packsize, unpack_text = string.sub, string.pack, string.packsize, string.unpack
local sort, unpack, concat = table.sort, table.unpack, table.concat
local insert, remove, move = table.insert, table.remove, table.move
local len, codepoint, offset, codes = utf8.len, utf8.codepoint, utf8.offset, utf8.codes
local tonumber, char, codes_to_text = tonumber, string.char, utf8.char
local tointeger, ult, max, min = math.tointeger, math.ult, math.max, math.min
local abs, ceil, floor, fmod, modf = math.abs, math.ceil, math.floor, math.fmod, math.modf
local places = tablework -- of a table, used or not (PATCHES.md of our copy of Lua)

for _, name in ipairs({
    "collectgarbage", "coroutine", "debug", "dofile", "io", "loadfile", "os", "package",
    "pcall", "print", "require", "tablework", "warn", "xpcall",
}) do
    _G[name] = nil
end
string.dump = nil

-- The C functions of Lua count no steps, so each that works by the length of what it is given
-- pays for it here (the list of the reviewed ones is in the tests, `work.rs`). One call is
-- bounded by the memory limit, so it may pay after its work; one whose work nothing bounds pays
-- before. Under FREE bytes the steps of the script are enough. A number may come as a text of any
-- length: multiplied by one it is read by the metamethod of the strings below, which pays. The
-- loops of this file count their turns, as `steps.rs` writes that in.
local FREE = 256
local ELEMENT = 16 -- bytes: a step for each value a C function moves
local FEW = 64 -- values that cost no more than their call
local COMPARED = 8 -- how often a sort of a few values looks at each
local pay_raw = pay
local function pay(bytes)
    if bytes > FREE then
        pay_raw(bytes)
    end
end

local function size(v)
    return type(v) == "string" and #v or 0
end

-- What the counted text of a script calls (`steps.rs`): its first entry is the steps left until
-- the host looks. `m` takes n more, and gives a loop its new count.
function steps.m(n)
    local left = steps[1] - n
    if left < 0 then
        steps[1] = left -- a look that fails leaves it, so the next statement of a handler looks
        left = look(left)
    end
    steps[1] = left
    return 0
end
steps.k = select

-- The values a call hands on beside others: each is moved once more.
function steps.v(...)
    local n = select("#", ...)
    if n > FEW then
        pay_raw(n * ELEMENT)
    end
    return ...
end

-- Two texts are equal byte by byte only when they are as long as each other.
local function pay_equal(a, b)
    if type(b) == "string" and #a == #b then
        pay_raw(#a)
    end
end

local function pay_order(a, b)
    if type(b) == "string" then
        pay(min(#a, #b))
    end
end

function steps.eq(a, b)
    if type(a) == "string" and #a > FREE then
        pay_equal(a, b)
    end
    return a == b
end

function steps.ne(a, b)
    if type(a) == "string" and #a > FREE then
        pay_equal(a, b)
    end
    return a ~= b
end

function steps.lt(a, b)
    if type(a) == "string" and #a > FREE then
        pay_order(a, b)
    end
    return a < b
end

function steps.le(a, b)
    if type(a) == "string" and #a > FREE then
        pay_order(a, b)
    end
    return a <= b
end

function steps.gt(a, b)
    if type(a) == "string" and #a > FREE then
        pay_order(a, b)
    end
    return a > b
end

function steps.ge(a, b)
    if type(a) == "string" and #a > FREE then
        pay_order(a, b)
    end
    return a >= b
end

-- The tables and their keys (L-script-lua-21 and 22). What follows keeps, by table:
local weak = { __mode = "k" }
local function by_table()
    return setmetatable_raw({}, weak)
end
local watched = by_table() -- true where a write takes the long way, `store`
local counts = by_table() -- the count of its keys (`keys.rs`), once a big one lost some
local depth = by_table() -- how many `__index` a read may follow before it gets to it
steps.w = watched
local over = by_table() -- the same, for the tables that have it as their metatable
local DEEPEST = 16 -- a read through as many costs as about ten others

-- Lua follows a chain of `__index` in one instruction, so a deep one is refused. `t` is read
-- after `hops` others: nothing is noted before all of the chain is known to be good.
local function reach(t, hops)
    local at, n = t, hops
    while type(at) == "table" and n > (depth[at] or 0) do
        if n > DEEPEST then
            error("an __index goes through more than " .. DEEPEST .. " tables")
        end
        local mt = meta(at)
        at, n = mt and rawget(mt, "__index"), n + 1
    end
    at, n = t, hops
    while type(at) == "table" and n > (depth[at] or 0) do
        depth[at] = n
        local mt = meta(at)
        if mt and n > (over[mt] or -1) then
            over[mt] = n
        end
        at, n = mt and rawget(mt, "__index"), n + 1
    end
end

-- The entries of a metatable that make Lua work by itself. `now` is given when the table that gets `v` is a
-- metatable: how deep the tables are that have it.
local special = {}
function special.__call(v, now)
    if now and v ~= nil and type(v) ~= "function" then
        error("__call must be a function")
    end
end
function special.__index(v, now)
    if now and type(v) == "string" then
        error("__index must be a table or a function")
    elseif now then
        reach(v, now + 1)
    end
end
function special.__newindex(v, now)
    if now and v ~= nil and type(v) ~= "function" then
        error("a __newindex that is a table is written before setmetatable")
    end
end

-- The collector goes through the tables with weak keys and strong values again and again, until
-- none of them has another live value; with both weak it goes through each once.
function special.__mode(v, now)
    if now and v ~= nil and v ~= "v" and v ~= "kv" and v ~= "vk" then
        error("__mode must be 'v' or 'kv': weak keys alone work outside the budget of a call")
    end
end

-- The metatable of the strings is one from the start.
over[getmetatable("")] = 0

-- What a new key goes to in place of a table that has `mt`, but for a function.
local function onward(mt)
    local on = mt and rawget(mt, "__newindex")
    if type(on) ~= "function" then
        return on
    end
end

-- Writes `v` at `k` of `t` itself. A table that lost a key may be full, and Lua builds a full one
-- again for each new key: from there on one of many places pays for that.
local function store(t, k, v)
    if type(k) == "string" and #k > FREE then
        pay_raw(#k)
    elseif special[k] then
        special[k](v, over[t])
    end
    local count = counts[t]
    if v ~= nil and count == nil and watched[t] then
        -- The keys are looked for in all places, but once, and to make them cost more.
        if places(t) > 2 * FEW then
            count = tally(t)
            counts[t] = count
        else
            watched[t] = getmetatable(t) ~= nil and onward(meta(t)) ~= nil
        end
    end
    if v == nil then
        if rawget(t, k) ~= nil then
            watched[t] = true
            if count then
                went(count, k)
            end
        end
    elseif count and rawget(t, k) == nil then
        came(count, k)
    end
    rawset_raw(t, k, v)
end

-- The long way of `t[k] = v`; `what` names `t` for the error.
local function write(what, t, k, v)
    if t == nil then
        error("attempt to index a nil value" .. what, 3)
    end
    if type(t) == "table" and (getmetatable(t) == nil or rawget(t, k) ~= nil) then
        store(t, k, v)
        return
    end
    -- Down a chain of `__newindex`, each table a turn.
    while type(t) == "table" do
        pay(size(k))
        local mt = meta(t)
        local on = mt and rawget(mt, "__newindex")
        if on == nil or rawget(t, k) ~= nil then
            break
        elseif type(on) == "function" then
            on(t, k, v)
            return
        end
        t = on
    end
    if type(t) == "table" then
        store(t, k, v)
    else
        t[k] = v -- Lua's own error, or what a value of the host does
    end
end

-- `t.k = v`, where `k` is a name, but none of `special`, or a number. The counted text asks the same
-- by itself before a call where it can (`places.rs`).
function steps.f(what, t, k, v)
    if v == nil or watched[t] or t == nil then
        write(what, t, k, v)
    else
        t[k] = v
    end
end

-- `t[k] = v`.
function steps.s(what, t, k, v)
    if v == nil or watched[t] or t == nil or special[k] or type(k) == "string" and #k > FREE then
        write(what, t, k, v)
    else
        t[k] = v
    end
end

-- The key of a read.
function steps.i(k)
    if type(k) == "string" and #k > FREE then
        pay_raw(#k)
    end
    return k
end
local key = steps.i

function _G.rawget(t, k)
    return (rawget(t, key(k)))
end

function _G.rawset(t, k, v)
    if type(t) == "table" then
        store(t, k, v)
        return t
    end
    return (rawset_raw(t, k, v))
end

function _G.rawequal(a, b)
    if type(a) == "string" and #a > FREE then
        pay_equal(a, b)
    end
    return (rawequal(a, b))
end

function _G.select(n, ...)
    if n and n ~= "#" then
        n = n * 1
    end
    return select(n, ...)
end

-- The length of the part from i to j of n bytes, as the functions of `string` read i and j.
local function span(n, i, j)
    i, j = tointeger(i and i * 1) or 1, tointeger(j and j * 1) or n
    if i < 0 then
        i = n + i + 1
    end
    if j < 0 then
        j = n + j + 1
    end
    return min(max(j, 0), n) - max(i, 1) + 1
end

-- Iteration in key order: numbers ascending, then strings by bytes, then false and true. The
-- order of Lua's own `next` is the one in which the keys came, and lists come first.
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
    if type(t) == "table" then
        pay(places(t)) -- Lua goes through the empty ones too
    end
    local keys, n, last, sorted, bytes = {}, 0, nil, true, 0
    local k = next_raw(t)
    while k ~= nil do
        local kind = type(k)
        if rank[kind] == nil then
            error("iterating a table with a key of type " .. kind .. " is not deterministic", 3)
        end
        -- The keys of a list come in order, and need no sort.
        if kind == "number" and (last == nil or last < k) then
            last = k
        else
            sorted = false
            if kind == "string" then
                bytes = bytes + #k
            end
        end
        n = n + 1
        keys[n] = k
        k = next_raw(t, k)
    end
    if not sorted then
        -- By the number of keys alone: how often `before` runs follows their order.
        pay(n * COMPARED * ELEMENT + bytes * COMPARED)
        sort(keys, before)
    end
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

-- The one NaN: the processor chooses the sign of another, and texts and bytes would show it.
local NAN = math.sqrt(-1)

-- What `string.format` may be given for `v`.
local function shown(v)
    if v ~= v then
        return NAN
    end
    local kind = type(v)
    if opaque[kind] then
        v = safe_tostring(v)
    elseif kind ~= "string" then
        return v
    end
    pay(#v)
    return v
end

function string.format(fmt, ...)
    if type(fmt) == "string" then
        pay(#fmt)
        if find(fmt, "p", 1, true) and find(gsub(fmt, "%%%%", ""), "%%[-+ #0-9.]*p") then
            error("string.format with %p shows an address, which is not deterministic", 2)
        end
    end
    local n = select("#", ...)
    if n == 1 then
        return (format_raw(fmt, shown((...))))
    end
    local args = { ... }
    for i = 1, n do
        args[i] = shown(args[i])
    end
    return (format_raw(fmt, unpack(args, 1, n)))
end

-- A finalizer runs at a time of the collector's own, so it would take steps from any call.
function setmetatable(t, mt)
    if type(t) == "table" and type(mt) == "table" then
        if rawget(mt, "__gc") ~= nil then
            error("a __gc finalizer is not allowed: finalizers run outside the budget of a call", 2)
        end
        local known, hops = over[mt], depth[t] or 0
        if known == nil then
            special.__call(rawget(mt, "__call"), hops)
            special.__mode(rawget(mt, "__mode"), hops)
        end
        if known == nil or known < hops then
            special.__index(rawget(mt, "__index"), hops)
            over[mt] = hops
        end
        if onward(mt) ~= nil then
            watched[t] = true
        end
    end
    return setmetatable_raw(t, mt)
end
