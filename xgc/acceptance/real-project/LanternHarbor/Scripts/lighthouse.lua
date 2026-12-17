-- LanternHarbor / Lighthouse：收集 2 盏灯，回码头按 E 点亮灯塔。
local SPEED = 2.6
local COLLECT_RADIUS = 1.0
local LANTERN_NAMES = { "Lantern.A", "Lantern.B" }
local PIER_MIN_X = 7.0
local PIER_MAX_X = 9.0
local PIER_MIN_Z = 1.85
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
    for i = 1, 2 do
        state_set(ctx, "got" .. i, 0)
    end
    ui_set_text(ctx, entity_id(ctx, "HUD.Score"), "Lanterns 0/2  Beacon dark")
    log(ctx, "Lighthouse: arrived at the point")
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

    local bx = state_get_or(ctx, "bx", 8.0)
    local bz = state_get_or(ctx, "bz", 2.0)
    local mx = axis(ctx, "MoveX")
    local my = axis(ctx, "MoveY")
    local len = math.sqrt(mx * mx + my * my)
    if len > 0.0001 then
        mx = mx / len
        my = my / len
        bx = bx + mx * SPEED * dt
        bz = bz - my * SPEED * dt
        if bx < 4.8 then bx = 4.8 end
        if bx > 10.8 then bx = 10.8 end
        if bz < -1.0 then bz = -1.0 end
        if bz > 2.1 then bz = 2.1 end
    end
    state_set(ctx, "bx", bx)
    state_set(ctx, "bz", bz)
    set_pos(ctx, bx, BOAT_Y, bz)

    local score = state_get_or(ctx, "score", 0)
    for i = 1, 2 do
        if state_get_or(ctx, "got" .. i, 0) == 0 then
            local lid = entity_id(ctx, LANTERN_NAMES[i])
            if lid ~= nil then
                local lp = entity_pos(ctx, lid)
                if lp ~= nil and dist2(bx, bz, lp.x, lp.z) <= COLLECT_RADIUS * COLLECT_RADIUS then
                    state_set(ctx, "got" .. i, 1)
                    score = score + 1
                    state_set(ctx, "score", score)
                    destroy(ctx, lid)
                    play_sound(ctx, "Resources/Audio/bell.wav", 0.8, 1.1)
                    log(ctx, string.format("Lighthouse: collected lantern %d/2", score))
                    ui_set_text(ctx, entity_id(ctx, "HUD.Score"),
                        string.format("Lanterns %d/2  Beacon dark", score))
                end
            end
        end
    end

    if state_get_or(ctx, "done", 0) == 1 then
        return
    end

    local in_pier = bx >= PIER_MIN_X and bx <= PIER_MAX_X and bz >= PIER_MIN_Z
    local all = score >= 2
    local pressed = action_pressed(ctx, "Interact")
    if all and in_pier and pressed then
        state_set(ctx, "done", 1)
        local shade = entity_id(ctx, "LampShade")
        if shade ~= nil then
            destroy(ctx, shade)
        end
        play_sound(ctx, "Resources/Audio/bell.wav", 0.9, 0.75)
        log(ctx, "Lighthouse: beacon lit! voyage complete")
        ui_set_text(ctx, entity_id(ctx, "HUD.Score"), "Lanterns 2/2  Beacon lit")
        set_hint(ctx, "Voyage complete. The harbor is safe tonight.")
        return
    end
    if pressed and in_pier and not all then
        log(ctx, string.format("Lighthouse: the beacon needs both lanterns (%d/2)", score))
    end
    if all then
        if in_pier then
            set_hint(ctx, "Press E to light the beacon")
        else
            set_hint(ctx, "Return to the pier and press E")
        end
    else
        set_hint(ctx, "WASD to sail. Gather 2 lanterns, then return to the pier and press E.")
    end
end
