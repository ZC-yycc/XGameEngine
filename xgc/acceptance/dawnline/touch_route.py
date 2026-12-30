"""在 Dawnline 副本中对照固定步、独立窗口的双指输入和 HUD。"""
from input_probe import compare

EVENTS = """frames 6
viewport 1280 720
1 touch 7 down 120 100 500
1 touch 21 down 360 180 1000
2 touch 21 move 420 190 400
3 touch 7 up 180 160 0
4 touch 21 cancel 420 190 0
5 touch 7 down 630 300 600
5 touch 7 up 630 300 0
"""

SCRIPT = """
local frame = 0
function update(ctx)
    frame = frame + 1
    local a, b = touch(ctx,7), touch(ctx,21)
    local ids = touch_ids(ctx)
    if frame == 1 then
        assert(touch_count(ctx) == 2 and #ids == 2 and ids[1] == 7 and ids[2] == 21)
        assert(a.phase == "started" and a.force == 0.5 and b.force == 1)
        assert(mouse_pressed(ctx,"left") and mouse_pos(ctx).x == 120)
    elseif frame == 2 then
        assert(touch_count(ctx) == 2 and a.phase == "stationary")
        assert(b.phase == "moved" and b.x == 420 and b.y == 190)
        assert(mouse_down(ctx,"left") and not mouse_pressed(ctx,"left"))
        assert(mouse_pos(ctx).x == 120)
    elseif frame == 3 then
        assert(touch_count(ctx) == 1 and a.phase == "ended")
        assert(b and not mouse_down(ctx,"left") and mouse_pos(ctx).x == 180)
    elseif frame == 4 then
        assert(touch_count(ctx) == 0 and a == nil and b.phase == "cancelled")
    elseif frame == 5 then
        assert(a.phase == "ended" and not b and mouse_pressed(ctx,"left"))
        assert(not mouse_down(ctx,"left") and mouse_pos(ctx).x == 630)
    elseif frame == 6 then
        assert(#ids == 0 and touch_count(ctx) == 0 and not mouse_pressed(ctx,"left"))
        log(ctx,"TOUCH OK")
    end
end
"""

if __name__ == "__main__":
    compare(__doc__, SCRIPT, EVENTS, "TOUCH", "六步双指、压力、取消、短按与主指针通过")
