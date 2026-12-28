-- 信标的世界坐标同时定义抵达范围和重生点。存档只记进度，读档时清掉半途保存的速度。
local slot = "ridge"
local chime = "Resources/Signal.wav"
local gust = "Resources/Gust.wav"
local jump_window = 16 / 60
local lamps, shoes, camera, altitude, scarf, hint, counter, fill
local leg, load_step, buffer, stride, facing, lens, time_left

local function color(id, r, g, b)
    xgc.set(id, "render.material", "base_color", {x=r, y=g, z=b, w=1})
end

local function progress(ctx)
    ui_set_text(ctx, counter, "loc://route.lit?n=" .. leg)
    ui_set_size(ctx, fill, math.max(0.1, 92 * leg), 5)
    for i = 1, #lamps do
        if i <= leg then
            color(lamps[i].id, 0.04, 0.98, 0.8)
        end
    end
end

local function announce(ctx, key)
    ui_set_text(ctx, hint, "loc://" .. key)
    time_left = (key == "route.resume" or key == "route.unreadable") and 4.5 or 2.3
end

local function reset(ctx, key)
    local p = lamps[leg].p
    set_pos(ctx, p.x, p.y + 0.06, 0)
    character_set_velocity(ctx, 0, 0, 0)
    buffer, stride, lens = 0, 0, p.x
    announce(ctx, key)
    log(ctx, "DAWN " .. key .. " " .. leg)
end

local function finish(ctx)
    log(ctx, "DAWN crossing 3")
    load_scene(ctx, "scenes/Summit.json")
end

function start(ctx)
    camera = entity_id(ctx, "Lens")
    altitude = entity_pos(ctx, camera).y
    hint = entity_id(ctx, "Status")
    counter = entity_id(ctx, "Count")
    fill = entity_id(ctx, "Progress")
    scarf = entity_id(ctx, "Scarf")
    shoes = {entity_id(ctx, "Boot.A"), entity_id(ctx, "Boot.B")}
    lamps = {[0]={p=pos(ctx)}}
    for i = 1, 3 do
        local id = entity_id(ctx, "Beacon." .. i)
        local p = entity_pos(ctx, id)
        p.y = p.y - 1.8
        lamps[i] = {id=id, p=p}
    end
    leg, buffer, stride, facing, lens, time_left = 0, 0, 0, 1, 0, 0
    progress(ctx)
    if save_get(ctx, "again") then
        -- 只有通关页主动选择再玩，才把旧进度换成起点。
        save_remove(ctx, "again")
        save_set(ctx, "leg", 0)
        save_game(ctx, slot)
        log(ctx, "DAWN restart 0")
    elseif has_save(ctx, slot) then
        load_step = 1
        load_game(ctx, slot)
    else
        log(ctx, "DAWN start 0")
    end
end

function update(ctx)
    -- 读盘在步末完成。首步内不能把尚未载入的变量当成新进度。
    if load_step then
        if load_step == 1 then load_step = 2 return end
        load_step = nil
        local n = save_get(ctx, "leg")
        if n == 0 or n == 1 or n == 2 or n == 3 then
            leg = math.floor(n)
            if leg == 3 then finish(ctx) return end
            progress(ctx)
            reset(ctx, "route.resume")
        else
            announce(ctx, "route.unreadable")
            log(ctx, "DAWN unreadable")
        end
        return
    end
    local dt, p = delta(ctx), pos(ctx)
    -- 控制器会在 Y=0 的隐式平面上站稳，必须在到达底面之前判定坠落。
    local fell = p.y < lamps[0].p.y - 2.75
    if fell or action_pressed(ctx, "Rescue") then
        reset(ctx, fell and "route.fell" or "route.reset")
        return
    end

    local dx = axis(ctx, "MoveX")
    if dx ~= 0 then facing = dx > 0 and 1 or -1 end
    local grounded = character_is_grounded(ctx)
    character_simple_move(ctx, dx * 5.5, 0, 0)
    -- 从两座中途信标跳到低台会多滞空几帧。允许提前按下并松开，落地只消费一次。
    buffer = action_pressed(ctx, "Jump") and jump_window or math.max(0, buffer - dt)
    if buffer > 0 and grounded and character_jump(ctx, 4.55) then
        buffer = 0
        play_sound(ctx, gust, 0.42, 1.0)
    end

    -- 镜头沿航线滑动，跳跃、坠落时保持地平线稳定。
    lens = lens + (p.x - lens) * math.min(1, dt * 9)
    set_entity_pos(ctx, camera, math.min(40.2, lens + 3.1), altitude, 12.0)
    local t = time(ctx)
    stride = stride + dt * 16 * math.abs(dx)
    local swing = grounded and math.sin(stride) * math.abs(dx) * 32 or 28
    set_entity_rot(ctx, shoes[1], 0, 0, swing)
    set_entity_rot(ctx, shoes[2], 0, 0, -swing)
    set_entity_rot(ctx, scarf, 0, facing < 0 and 180 or 0, -10 + math.sin(t * 7) * 8)
    for i = 1, 3 do
        set_entity_rot(ctx, lamps[i].id, 0, t * 70, 0)
    end

    time_left = time_left - dt
    if time_left <= 0 and time_left + dt > 0 then ui_set_text(ctx, hint, "loc://route.goal") end
    local target = lamps[leg+1].p
    if grounded and math.abs(p.y-target.y) < 0.18 and math.abs(p.x-target.x) < 1.65 then
        leg = leg + 1
        save_set(ctx, "leg", leg)
        save_game(ctx, slot)
        progress(ctx)
        play_sound(ctx, chime, 0.68, 1.0)
        announce(ctx, "route.checkpoint")
        log(ctx, "DAWN lamp " .. leg)
        if leg == 3 then finish(ctx) end
    end
end
