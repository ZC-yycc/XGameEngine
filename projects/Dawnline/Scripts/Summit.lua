-- 通关与重玩必须走实际场景切换。重玩标记只在本次会话传给起点。
local button, sun, ship, rotor

function start(ctx)
    button = entity_id(ctx, "Again")
    sun = entity_id(ctx, "Prism")
    ship = entity_id(ctx, "Airship")
    rotor = entity_id(ctx, "Rotor")
    play_sound(ctx, "Resources/Signal.wav", 0.7, 0.8)
    log(ctx, "DAWN summit")
end

function update(ctx)
    local t = time(ctx)
    set_entity_pos(ctx, ship, math.sin(t * 0.7) * 0.22, math.sin(t * 1.7) * 0.16, 0)
    set_entity_rot(ctx, rotor, t * 230, 0, 0)
    set_entity_rot(ctx, sun, 0, t * 32, 0)
    if ui_clicked(ctx, button) or action_pressed(ctx, "Interact") then
        save_set(ctx, "again", true)
        load_scene(ctx, "scenes/Ridge.json")
    end
end
