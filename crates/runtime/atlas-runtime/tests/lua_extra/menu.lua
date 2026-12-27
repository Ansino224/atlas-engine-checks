-- The Lua twin of tests/ui_project/scripts/menu.as: the menu's Start button (the event `start`)
-- hides the menu and, the screen being known, lifts every placed entity one metre; the input
-- action `jump` moves it one metre along x and shows the menu again; a screen that does not
-- exist is not shown (z stays); the action `fail` hides the HUD and then fails, so the HUD stays.
access = { writes = { "LocalTransform" } }

function tick(e)
    local t = e.LocalTransform.translation
    if ui_event("start") and ui_hide("menu") then
        t.y = t.y + 1.0
    end
    if action_pressed("jump") then
        t.x = t.x + 1.0
        ui_show("menu")
    end
    if ui_show("nowhere") then
        t.z = t.z + 100.0
    end
    if action_pressed("fail") then
        ui_hide("hud")
        error("stop")
    end
end
