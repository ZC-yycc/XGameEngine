-- 在场景中移动 Player 和 Star.* 就能改路线。星星按实体编号记进度，不依赖摆放顺序。
local stars, origin, facing, count, heading, help, again, loading, layout
local speed, radius = 3.5, 0.46
local limit_x, limit_y = 5.6, 2.7

-- 此模板用固定相机。把越界对象名和允许范围直接交给 Play 诊断。
local function check_point(name, p)
    assert(math.abs(p.x) <= limit_x and math.abs(p.y) <= limit_y,
        name .. " 超出飞行范围，请把 X 调到 ±" .. limit_x .. "、Y 调到 ±" .. limit_y .. " 以内")
end

local function label(ctx, y, w, text, size)
    local id = ui_spawn_label(ctx, text, 0, 0, size)
    ui_set_rect(ctx, id, 0.5, y, 0.5, y, -w/2, 18-70*y, w/2, 54-70*y)
    ui_set_text_align(ctx, id, "center")
    return id
end

local function refresh(ctx)
    count = 0
    for _, star in ipairs(stars) do
        if star.lit then count = count + 1 end
        local c = star.lit and {x=0.02,y=0.9,z=0.78,w=1} or {x=1,y=0.52,z=0.035,w=1}
        xgc.set(star.id, "render.material", "base_color", c)
    end
    local won = count == #stars
    ui_set_text(ctx, heading, won and "loc://won" or ("loc://stars?n=" .. count .. "&total=" .. #stars))
    ui_set_visible(ctx, again, won)
    ui_set_visible(ctx, help, not won)
end

local function return_to_start(ctx)
    set_pos(ctx, origin.x, origin.y, origin.z)
    set_rot(ctx, facing.x, facing.y, facing.z)
end

local function restart(ctx)
    for _, star in ipairs(stars) do
        star.lit = false
        entity_save_set(ctx, star.id, "lit", false)
    end
    return_to_start(ctx)
    refresh(ctx)
end

local function checkpoint(ctx)
    save_set(ctx, "layout", layout)
    save_game(ctx, "collect")
end

-- 宿主会套用整场变换。只在有存档时、生成临时界面之前记下这次打开的关卡。
local function remember_scene(ctx)
    local poses = {}
    for i = 0, entity_count(ctx) - 1 do
        local id = entity_at(ctx, i)
        poses[#poses+1] = {
            id=id, p=entity_pos(ctx, id), r=entity_rot(ctx, id), s=entity_scale(ctx, id)
        }
    end
    return poses
end

local function differs(a, b)
    return a.x ~= b.x or a.y ~= b.y or a.z ~= b.z
end

-- 模板先建父节点，再建光芒、驾驶舱等子节点。先还原起点再核对子节点的世界位置，
-- 最后才让整艘飞船回到存档点，避免把驾驶舱留在起点。
local function restore_scene(ctx, poses, resume)
    local p, r = pos(ctx), rot(ctx)
    return_to_start(ctx)
    for _, pose in ipairs(poses) do
        local id, scale, angle, point = pose.id, pose.s, pose.r, pose.p
        if differs(entity_scale(ctx, id), scale) then
            set_entity_scale(ctx, id, scale.x, scale.y, scale.z)
        end
        if differs(entity_rot(ctx, id), angle) then
            set_entity_rot(ctx, id, angle.x, angle.y, angle.z)
        end
        if differs(entity_pos(ctx, id), point) then
            set_entity_pos(ctx, id, point.x, point.y, point.z)
        end
    end
    if resume then
        set_pos(ctx, p.x, p.y, p.z)
        set_rot(ctx, r.x, r.y, r.z)
    end
end

function start(ctx)
    origin, facing, stars = pos(ctx), rot(ctx), {}
    check_point("Player", origin)
    local route = {string.format("%.9g,%.9g", origin.x, origin.y)}
    for i = 0, entity_count(ctx) - 1 do
        local id = entity_at(ctx, i)
        local name = entity_name(ctx, id)
        if string.sub(name, 1, 5) == "Star." then
            local p = entity_pos(ctx, id)
            check_point(name, p)
            stars[#stars+1] = {id=id, p=p, lit=false}
            route[#route+1] = string.format("%d:%.9g,%.9g", id, p.x, p.y)
        end
    end
    assert(#stars > 0, "请保留至少一个名称以 Star. 开头的收集目标")
    layout = table.concat(route, "/")
    if has_save(ctx, "collect") then
        loading = {poses=remember_scene(ctx), pending=true}
        load_game(ctx, "collect")
    end
    local panel = ui_spawn_panel(ctx, 0, 0, 340, 50)
    ui_set_rect(ctx, panel, 0.5, 0, 0.5, 0, -170, 10, 170, 62)
    ui_set_bg_color(ctx, panel, 0.025, 0.067, 0.14, 0.92)
    ui_set_radius(ctx, panel, 16)
    heading = label(ctx, 0, 330, "loc://won", 22)
    ui_set_text_color(ctx, heading, 1, 0.84, 0.42, 1)
    help = label(ctx, 1, 510, "loc://move", 16)
    again = ui_spawn_button(ctx, "loc://again", 0, 0, 224, 44)
    ui_set_rect(ctx, again, 0.5, 1, 0.5, 1, -112, -66, 112, -22)
    ui_set_radius(ctx, again, 13)
    refresh(ctx)
end

function update(ctx)
    -- 读档在步末完成。沿用关卡当前的星星位置，即使作者在两次预览间移动过它。
    if loading then
        if loading.pending then loading.pending = false return end
        local resume = save_get(ctx, "layout") == layout
        restore_scene(ctx, loading.poses, resume)
        loading = nil
        for _, star in ipairs(stars) do
            star.lit = resume and entity_save_get(ctx, star.id, "lit") == true
            if not resume then entity_save_set(ctx, star.id, "lit", false) end
        end
        -- 改过路线后，真正点亮下一颗之前不覆盖旧槽位。
        refresh(ctx)
        return
    end
    if count == #stars then
        if ui_clicked(ctx, again) or action_pressed(ctx, "Interact") then
            restart(ctx)
            checkpoint(ctx)
        end
        return
    end
    local p = pos(ctx)
    local x, y = axis(ctx, "MoveX"), axis(ctx, "MoveY")
    local length = math.sqrt(x*x + y*y)
    if action_pressed(ctx, "Rescue") then
        return_to_start(ctx)
        return
    end
    if length > 0 then
        local step = speed * delta(ctx) / math.max(1, length)
        p.x = math.max(-limit_x, math.min(limit_x, p.x + x*step))
        p.y = math.max(-limit_y, math.min(limit_y, p.y + y*step))
        set_pos(ctx, p.x, p.y, p.z)
        set_rot(ctx, 0, 0, math.deg(math.atan(-x, y)))
    end
    local changed = false
    for _, star in ipairs(stars) do
        local dx, dy = star.p.x - p.x, star.p.y - p.y
        if not star.lit and dx*dx + dy*dy <= radius*radius then
            star.lit, changed = true, true
            entity_save_set(ctx, star.id, "lit", true)
        end
    end
    if changed then
        refresh(ctx)
        checkpoint(ctx)
    end
end
