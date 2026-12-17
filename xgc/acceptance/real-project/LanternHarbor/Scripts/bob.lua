-- LanternHarbor / 浮标：绕出生点做确定性的正弦漂移（只动自身）。
local AMP_X = 1.2
local AMP_Y = 0.06
local RATE_X = 0.9
local RATE_Y = 1.7

function start(ctx)
    local p = pos(ctx)
    state_set(ctx, "x0", p.x)
    state_set(ctx, "y0", p.y)
    state_set(ctx, "z0", p.z)
    state_set(ctx, "t", 0.0)
end

function fixed_update(ctx)
    local t = state_get_or(ctx, "t", 0.0) + delta(ctx)
    state_set(ctx, "t", t)
    local x0 = state_get_or(ctx, "x0", 0.0)
    local y0 = state_get_or(ctx, "y0", 0.55)
    local z0 = state_get_or(ctx, "z0", 2.6)
    set_pos(ctx,
        x0 + math.sin(t * RATE_X) * AMP_X,
        y0 + math.sin(t * RATE_Y) * AMP_Y,
        z0)
end
