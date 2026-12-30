"""验证游戏脚本切换暂停状态后共用按键和轴向互斥，松开后才能重新触发。"""
from input_probe import compare

MAP = """InputMap(
    actions: {"Jump":[Key(Space)], "Resume":[Key(Space)], "Interact":[Key(KeyE)], "Rescue":[Key(KeyR)]},
    axes: {"MoveX":(positive:[Key(KeyD)],negative:[Key(KeyA)]), "Select":(positive:[Key(KeyD)])},
    contexts: {"Jump":Gameplay, "Resume":PausedMenu, "MoveX":Gameplay, "Select":PausedMenu},
)
"""

EVENTS = """frames 6
1 Space down
1 D down
2 E down
3 D up
3 D down
3 Space up
3 Space down
4 E up
5 Space up
5 D up
6 D down
6 Space down
6 Space up
"""

SCRIPT = """
local step = 0
local function inactive(ctx, name)
    assert(not action_down(ctx, name) and not action_pressed(ctx, name))
    assert(not action_released(ctx, name))
end
function update(ctx)
    step = step + 1
    inactive(ctx, "Resume")
    assert(axis(ctx, "Select")==0)
    if step == 1 then
        assert(action_pressed(ctx, "Jump") and axis(ctx, "MoveX")==1)
        set_game_paused(ctx, true)
    elseif step < 6 then
        assert(step >= 4 and axis(ctx, "MoveX")==0)
        inactive(ctx, "Jump")
    else
        assert(action_pressed(ctx, "Jump") and action_released(ctx, "Jump"))
        assert(not action_down(ctx, "Jump") and axis(ctx, "MoveX")==1)
        log(ctx, "CONTEXT OK")
    end
end
function paused_update(ctx)
    step = step + 1
    inactive(ctx, "Jump")
    assert(axis(ctx, "MoveX")==0)
    if step == 2 then
        inactive(ctx, "Resume")
        assert(action_pressed(ctx, "Interact") and axis(ctx, "Select")==0)
    else
        assert(step==3 and axis(ctx, "Select")==1)
        assert(action_pressed(ctx, "Resume") and not action_released(ctx, "Resume"))
        set_game_paused(ctx, false)
    end
end
"""

if __name__ == "__main__":
    compare(__doc__, SCRIPT, EVENTS, "CONTEXT", "暂停与游玩的按键和轴向隔离通过", MAP)
