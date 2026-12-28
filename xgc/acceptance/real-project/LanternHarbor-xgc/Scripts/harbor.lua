-- LanternHarbor / Harbor：驾船收集 3 盏灯，回码头按 E 起航去灯塔。
-- 脚本挂在 Boat 实体上：set_pos 改的是自身（船）的位置。
local SPEED = 2.6
local COLLECT_RADIUS = 1.0
local LANTERN_NAMES = { "Lantern.1", "Lantern.2", "Lantern.3" }
local DOCK_MIN_X = -7.25
local DOCK_MAX_X = -4.20
local DOCK_MIN_Z = 1.45
local BOAT_Y = 0.35

local function dist2(ax, az, bx, bz)
    local dx = ax - bx
    local dz = az - bz
    return dx * dx + dz * dz
end

function start(ctx)
    local p = pos(ctx)
    state_set(ctx, "bx", p.x)
    state_set(ctx, "bz", p.z)
    state_set(ctx, "t", 0.0)
    state_set(ctx, "score", 0)
    state_set(ctx, "done", 0)
    state_set(ctx, "hint", "")
    for i = 1, 3 do
        state_set(ctx, "got" .. i, 0)
    end
    ui_set_text(ctx, entity_id(ctx, "HUD.Score"), "Lanterns 0/3  Cargo 0/2")
    log(ctx, "Harbor: voyage started")
end

local function set_hint(ctx, text)
    if state_get_or(ctx, "hint", "") ~= text then
        state_set(ctx, "hint", text)
        ui_set_text(ctx, entity_id(ctx, "HUD.Hint"), text)
    end
end

function fixed_update(ctx)
    local dt = delta(ctx)
    local t = state_get_or(ctx, "t", 0.0) + dt
    state_set(ctx, "t", t)

    local bx = state_get_or(ctx, "bx", -5.5)
    local bz = state_get_or(ctx, "bz", 1.0)
    local mx = axis(ctx, "MoveX")
    local my = axis(ctx, "MoveY")
    local len = math.sqrt(mx * mx + my * my)
    if len > 0.0001 then
        mx = mx / len
        my = my / len
        bx = bx + mx * SPEED * dt
        bz = bz - my * SPEED * dt
        if bx < -7.2 then bx = -7.2 end
        if bx > 4.6 then bx = 4.6 end
        if bz < -2.4 then bz = -2.4 end
        if bz > 1.9 then bz = 1.9 end
    end
    state_set(ctx, "bx", bx)
    state_set(ctx, "bz", bz)
    set_pos(ctx, bx, BOAT_Y, bz)

    local score = state_get_or(ctx, "score", 0)
    for i = 1, 3 do
        if state_get_or(ctx, "got" .. i, 0) == 0 then
            local lid = entity_id(ctx, LANTERN_NAMES[i])
            if lid ~= nil then
                local lp = entity_pos(ctx, lid)
                if lp ~= nil and dist2(bx, bz, lp.x, lp.z) <= COLLECT_RADIUS * COLLECT_RADIUS then
                    state_set(ctx, "got" .. i, 1)
                    score = score + 1
                    state_set(ctx, "score", score)
                    destroy(ctx, lid)
                    play_sound(ctx, "Resources/Audio/bell.wav", 0.8, 1.0)
                    log(ctx, string.format("Harbor: collected lantern %d/3", score))
                    ui_set_text(ctx, entity_id(ctx, "HUD.Score"),
                        string.format("Lanterns %d/3  Cargo 0/2", score))
                end
            end
        end
    end

    if state_get_or(ctx, "done", 0) == 1 then
        return
    end

    local in_dock = bx <= DOCK_MAX_X and bx >= DOCK_MIN_X and bz >= DOCK_MIN_Z
    local all = score >= 3
    local pressed = action_pressed(ctx, "Interact")
    if all and in_dock and pressed then
        state_set(ctx, "done", 1)
        set_hint(ctx, "Casting off to the lighthouse...")
        play_sound(ctx, "Resources/Audio/tide.wav", 0.7, 0.8)
        log(ctx, "Harbor: cast off to the lighthouse")
        load_scene(ctx, "scenes/lighthouse.json")
        return
    end
    if pressed and in_dock and not all then
        log(ctx, string.format("Harbor: dock master needs all 3 lanterns (%d/3)", score))
    end
    if all then
        if in_dock then
            set_hint(ctx, "Press E to cast off to the lighthouse")
        else
            set_hint(ctx, "Return to the dock and press E")
        end
        ui_set_text(ctx, entity_id(ctx, "HUD.Score"), "Lanterns 3/3  Cargo 0/2")
    else
        set_hint(ctx, "WASD to sail. Gather 3 lanterns, then dock and press E.")
    end
end
