-- 三个钩子给出彼此不同的世界位置。Bobber 的起始高度应读到 fixed_update 的提交值。
local step = 0

function start(ctx)
    set_pos(ctx, 8, 3, -6)
end

function update(ctx)
    set_pos(ctx, 9, 5, -7)
end

function fixed_update(ctx)
    step = step + 1
    set_pos(ctx, -2 + step, 7 + step, 4 - step)
end
