-- 世界中的目标标记同时用于指路和判定进度；沿用角色脚本处理行走、起跳和落地。
local BEEP = "guid://9b1f53440712e1c691708b1f952e9208"
local amber = { x = 0.96, y = 0.53, z = 0.045, w = 1.0 }
local teal = { x = 0.055, y = 0.63, z = 0.49, w = 1.0 }
local objectives = { "潮标", "桥段", "终端" }
local level, hint, progress, fill, controls, title
local route, checkpoint, completed, rescued, last_meter

local function mark(target, color)
    xgc.set(target.id, "render.material", "base_color", color)
end

local function meter(ctx, text)
    if text ~= last_meter then
        ui_set_text(ctx, progress, text)
        last_meter = text
    end
end

local function fill_bar(ctx)
    ui_set_offset(ctx, fill, 0, 0, 378 * completed / #route, 6)
end

local function target_floor(target)
    return target.p.y - 0.9
end

local function position_at(target)
    return { x = target.p.x, y = target_floor(target) + 0.10, z = target.p.z }
end

local function rescue(ctx)
    set_pos(ctx, checkpoint.x, checkpoint.y, checkpoint.z)
    rescued = rescued + 1
    log(ctx, string.format("M2_COURSE_RESCUE %d %d", level, completed))
end

local function direction(dx, dz)
    if math.abs(dx) > math.abs(dz) * 0.55 then
        if dx > 0 then return "右 D" end
        return "左 A"
    end
    if dz > 0 then return "后 S" end
    return "前 W"
end

function start(ctx)
    level = scene_index(ctx) + 1
    route, completed, rescued = {}, 0, 0
    checkpoint = pos(ctx)
    checkpoint.y = checkpoint.y + 0.10
    title = entity_id(ctx, "HUD.Title")
    hint = entity_id(ctx, "HUD.Hint")
    progress = entity_id(ctx, "HUD.ClickCount")
    fill = entity_id(ctx, "Bar.Fill")
    controls = entity_id(ctx, "HUD.Controls")
    for i = 1, 99 do
        local id = entity_id(ctx, string.format("Course.Target.%02d", i))
        if id == 0 then break end
        route[i] = { id = id, p = entity_pos(ctx, id) }
    end
    mark(route[1], amber)
    log(ctx, "M2_COURSE_ENTER " .. level)
end

function update(ctx)
    local p = pos(ctx)
    if p.y < checkpoint.y - 3.0 or (completed < #route and action_pressed(ctx, "Rescue")) then
        rescue(ctx)
        return
    end
    if completed == #route then
        if level < #objectives and action_pressed(ctx, "Confirm") then
            load_scene_at(ctx, level)
        end
        return
    end

    local target = route[completed + 1]
    local dx, dz = target.p.x - p.x, target.p.z - p.z
    local distance = math.sqrt(dx * dx + dz * dz)
    local terminal = level == 3 and completed + 1 < #route
    local nearby = distance < (terminal and 2.2 or 1.45)
        and math.abs(p.y - target_floor(target)) < 0.55
        and character_is_grounded(ctx)
    local count = string.format("%s %02d / %02d", objectives[level], completed,
        level == 3 and #route - 1 or #route)
    if nearby and terminal then
        meter(ctx, count .. "    在范围内 · Enter 接通")
    else
        meter(ctx, string.format("%s    %s · %d 米", count, direction(dx, dz), math.ceil(distance)))
    end
    if not nearby or (terminal and not action_pressed(ctx, "Confirm")) then return end

    completed = completed + 1
    checkpoint = position_at(target)
    mark(target, teal)
    fill_bar(ctx)
    log(ctx, string.format("M2_COURSE_CHECK %d %d/%d", level, completed, #route))
    if completed < #route then
        mark(route[completed + 1], amber)
        if level == 3 and completed == #route - 1 then
            ui_set_text(ctx, hint, "电路已接通，沿导线走到亮起的出口")
        end
        return
    end

    play_sound(ctx, BEEP, 0.72, 0.94 + level * 0.13)
    log(ctx, "M2_COURSE_CLEAR " .. level)
    if level == #objectives then
        ui_set_text(ctx, title, "远岸接力   全线通电")
        ui_set_text(ctx, hint, "三关全部完成，已抵达中继站出口")
        meter(ctx, "终端 08 / 08    课程完成 3 / 3")
        ui_set_text(ctx, controls, "信号畅通")
        log(ctx, "M2_COURSE_WIN")
    else
        ui_set_text(ctx, hint, "本关完成，按 Enter 前往下一关")
        meter(ctx, string.format("%s %02d / %02d    已完成", objectives[level], completed, #route))
    end
end
