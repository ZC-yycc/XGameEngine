-- 角色联调样例。脚本读取刚结束的控制器运动，新命令在下一步参与碰撞。
function fixed_update(ctx)
    local v = character_velocity(ctx)
    local speed = math.sqrt(v.x * v.x + v.z * v.z)
    set_anim_param(ctx, "speed", speed)
    local air = not character_is_grounded(ctx)
    set_anim_layer_param(ctx, "upper", "survey", air and 1 or 0)
    set_anim_layer_weight(ctx, "upper", air and 0.6 or 0)

    if action_pressed(ctx, "Reset") then
        set_pos(ctx, 0, 0, 0)
        character_set_velocity(ctx, 0, 0, 0)
        return
    end
    if action_pressed(ctx, "Jump") and not air then
        character_jump(ctx, 5.5)
    end
    local rate = action_down(ctx, "Run") and 3.6 or 1.2
    character_simple_move(ctx, axis(ctx, "MoveX") * rate, 0, 0)
end

function on_anim_event(ctx, name)
    if name == "Footfall" then
        state_set(ctx, "footfalls", state_get_or(ctx, "footfalls", 0) + 1)
    end
end
