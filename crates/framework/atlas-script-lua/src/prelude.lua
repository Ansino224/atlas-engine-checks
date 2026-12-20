-- The sandbox of atlas-script-lua, run once on every new state before the script
-- (ADR 0047, amendment of 2026-11-28, decision 3). It removes what reaches outside the script
-- or runs outside the instruction budget, and replaces what could show a memory address or
-- depend on the hash seed of the state, so the same script gives the same world every time.
local host, check_text = ...

local type, error, select, rawget, rawequal = type, error, select, rawget, rawequal
local next_raw, tostring_raw, getmetatable = next, tostring, getmetatable
local setmetatable_raw, load_raw = setmetatable, load
local format_raw, gsub, find, byte = string.format, string.gsub, string.find, string.byte
local sort, unpack = table.sort, table.unpack
local tointeger = math.tointeger

for _, name in ipairs({
    "collectgarbage", "coroutine", "debug", "dofile", "io", "loadfile", "os", "package",
    "pcall", "print", "require", "warn", "xpcall",
}) do
    _G[name] = nil
end
string.dump = nil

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
    if type(fmt) == "string" and find(gsub(fmt, "%%%%", ""), "%%[-+ #0-9.]*p") then
        error("string.format with %p shows an address, which is not deterministic", 2)
    end
    local n = select("#", ...)
    local args = { ... }
    for i = 1, n do
        if opaque[type(args[i])] then
            args[i] = safe_tostring(args[i])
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

-- Text only, checked like the script itself.
function load(chunk, name, _, ...)
    if type(chunk) ~= "string" then
        error("load takes a string in the sandbox", 2)
    end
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
dt = host_call("dt")
action_value = host_call("action_value")
action_down = host_call("action_down")
action_pressed = host_call("action_pressed")
action_released = host_call("action_released")
ui_event = host_call("ui_event")
ui_show = host_call("ui_show")
ui_hide = host_call("ui_hide")
sound_play = host_call("sound_play")
sound_play_at = host_call("sound_play_at")
sound_stop = host_call("sound_stop")
sound_volume = host_call("sound_volume")
sound_pitch = host_call("sound_pitch")
sound_position = host_call("sound_position")
sound_bus = host_call("sound_bus")
sound_playing = host_call("sound_playing")
sound_clip = host_call("sound_clip")
save_slot = host_call("save_slot")
load_slot = host_call("load_slot")
delete_slot = host_call("delete_slot")
slot_exists = host_call("slot_exists")
anim_set_float = host_call("anim_set_float")
anim_set_bool = host_call("anim_set_bool")
anim_trigger = host_call("anim_trigger")
