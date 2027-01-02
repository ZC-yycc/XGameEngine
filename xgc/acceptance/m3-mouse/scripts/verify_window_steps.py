"""在独立工程里逐步核对正式入口的单窗与跨窗试玩。"""
import argparse
from functools import partial
import json
from pathlib import Path
import time

from PIL import Image, ImageGrab
from verify_entry import configure_display, ct, find, owner, resize_client, run, user, win
from verify_projects import snapshot

# 只用当前场景已有的相机、立方体与脚本组件。不需要项目插件或原工程的写权限。
SOURCE = Path(__file__).resolve().parents[4] / "projects/XGame/scenes/showcase.json"
PROBE = """local n = 0
function update(ctx)
    n = n + 1
    local held = key_down(ctx, "W") and 1 or 0
    local edge = key_pressed(ctx, "Space") and 1 or 0
    local x = n % 2 == 1 and -0.8 or 0.8
    set_pos(ctx, x, 0, 0)
    log(ctx, "clock " .. n .. " " .. time(ctx) .. " " .. delta(ctx) .. " " .. held .. " " .. edge)
end
"""


def project(root):
    data = json.loads(SOURCE.read_bytes())
    world = data["payload"]
    entities = {e["id"]: e for e in world["entities"]}
    cube, eye = entities["16"], entities["35"]
    world["entities"] = [cube, eye]
    for entity, keep, z in [(cube, {257, 259, 261, 513, 769}, 0), (eye, {257, 259, 261, 515}, 5)]:
        items = {c["component"]: c for c in entity["components"]}
        entity["components"] = [items[key] for key in sorted(keep)]
        for key in (257, 261):
            fields = dict(items[key]["fields"])
            fields["position"]["value"] = [0.0, 0.0, float(z)]
            fields["rotation"]["value"] = [0.0, 0.0, 0.0, 1.0]
    script = next(c for c in cube["components"] if c["component"] == 769)
    dict(script["fields"])["paths"]["value"] = [{"kind": "string", "value": "Scripts/probe.lua"}]
    root.mkdir()
    # 首次打开会创建项目锁。先备齐文件，连锁文件的内容与时间也一并复核。
    (root / ".xgc-project.lock").touch(exist_ok=False)
    (root / "Scripts").mkdir()
    (root / "Scripts/probe.lua").write_text(PROBE, encoding="utf8")
    (root / "showcase.json").write_text(json.dumps(data), encoding="utf8")
    (root / "project.xgc").write_text("""(
    format_version: 5, game_id: "00ba913450c14c249bff029bc806c1ea",
    name: "Window Steps", next_entity_id: %s,
    scene_catalog: (
        entry_scene: "showcase.json", build_order: ["showcase.json"],
        files: [(scene: "showcase.json", world: "showcase.json")],
    ),
    content: (models: "Resources", textures: "Resources", audio: "Resources",
              prefabs: "Prefabs", scripts: "Scripts"),
)
""" % world["next_id"], encoding="utf8")
    return root


def events(folder):
    # 写入 stderr 的末行可能还没结束。只读已经完整落盘的记录。
    lines = (folder / "launch.log").read_bytes().split(b"\n")[:-1]
    records = []
    for line in lines:
        if line.startswith(b"[lua] clock "):
            n, elapsed, dt, held, edge = line.split()[2:]
            records.append((int(n), float(elapsed), float(dt), int(held), int(edge)))
    return records


def verify(records, stats):
    paused = stats["paused"]
    assert len(records) == stats["stopped"] > paused + 6 and paused >= 3
    # 用包围整个运行段的单调时钟给出固定步上限。慢机可少走，不能因两窗而走两倍。
    assert (paused - 1) * 1_000_000_000 <= stats["active_ns"] * 60, stats
    assert stats["manual"] == [paused + n for n in range(1, 5)], stats
    for i, (n, elapsed, dt, _, _) in enumerate(records):
        assert n == i + 1 and abs(dt - 1 / 60) < 1e-6, (n, i, dt)
        assert abs(elapsed - records[0][1] - i * dt) < 1e-4, (n, elapsed)
    held = [v[3] for v in records]
    assert sum(held) >= 12 and held[0] == held[paused - 1] == 0
    assert sum(a != b for a, b in zip(held, held[1:])) == 2, "W 需要一次按下、一次释放"
    assert sum(r[4] for r in records) == 1 and any(r[3:] == (1, 1) for r in records[:paused])
    assert not any(held[paused:]), "暂停、单步或恢复时重放了 W"


def check_positions(views, step):
    # 场景没有天空盒，画面中仅有一枚立方体。检查它相对于镜头中心的位置，
    # 防止浮窗落后一帧时，两张图虽然都在动，显示的却是相反的位置。
    for view in views:
        box = view.getbbox()
        assert box and box[2] - box[0] > 20 and box[3] - box[1] > 20, "没有看见方块"
        offset = (box[0] + box[2] - view.width) / 2
        if step == 0:
            assert abs(offset) <= 3, (step, box, offset)
        else:
            assert (offset < -15 if step % 2 else offset > 15), (step, box, offset)


def exercise(size, separate, hwnd, folder, wait, click, frame, post):
    width, height = size
    pid = owner(hwnd)
    assert user.GetDpiForWindow(hwnd) == 96
    resize_client(hwnd, size, wait, frame)
    play, pause, step = [width - x for x in (608, 510, 415)]
    click(260, 19)
    time.sleep(0.25)
    target = hwnd
    if separate:
        original = frame().convert("RGB")
        original.save(folder / "before.png")
        start = (54 << 16) | (round(width * 0.2) + 98)
        end = (240 << 16) | (width + 120)
        post((0x200, 0, start), (0x201, 1, start), (0x200, 1, end), (0x202, 0, end))
        target = wait(lambda: find(pid).get("Game"), "独立 Game 窗口")
        assert target != hwnd and user.GetDpiForWindow(target) == 96

    def activate(window):
        if owner(window) != pid or user.GetForegroundWindow() not in (hwnd, target):
            raise RuntimeError("仅在本次编辑器的两个窗口之间切换")
        if user.GetForegroundWindow() != window:
            if not user.SetForegroundWindow(window):
                raise RuntimeError("激活本进程窗口失败")
            wait(lambda: user.GetForegroundWindow() == window, "本进程切换焦点")
        time.sleep(0.16)

    def send(message, key, data):
        if owner(target) != pid or user.GetForegroundWindow() != target:
            raise RuntimeError("游戏窗口归属或焦点改变")
        if not user.PostMessageW(target, message, key, data):
            raise ct.WinError(ct.get_last_error())

    def capture(label, n=0):
        time.sleep(0.23)
        main = frame().convert("RGB")
        assert main.size == size and main.getpixel((2, height - 1)) == (31, 35, 42)
        main.save(folder / f"{label}.png")
        views = [main.crop((round(width * 0.22), 132, round(width * 0.74), round(height * 0.58)))]
        if separate:
            assert owner(target) == pid
            game = ImageGrab.grab(window=target).convert("RGB")
            game.save(folder / f"{label}-game.png")
            w, h = game.size
            assert w > 200 and h > 160
            views.append(game.crop((12, h // 3, w - 12, h * 2 // 3)))
        check_positions(views, n)
        return [v.tobytes() for v in views], main.crop((8, height - 26, 185, height - 6)).tobytes()

    activate(hwnd)
    click(260, 19)
    capture("edit")
    if separate:
        # 拖出 Game 前后，选择、属性及 Undo、Redo、Save 状态保持不变。
        with Image.open(folder / "edit.png") as edit:
            for area in ((width - 264, 4, width - 5, 34), (0, 70, 230, 124),
                         (round(width * 0.77), 70, width, height // 2)):
                assert original.crop(area).tobytes() == edit.crop(area).tobytes(), area
    assert not events(folder), "编辑预览启动了脚本"
    start_ns = time.monotonic_ns()
    click(play, 19)
    wait(lambda: len(events(folder)) >= 3, "首次固定步")
    activate(target)
    if separate:
        w, h = ImageGrab.grab(window=target).size
        pt = (h * 3 // 5 << 16) | (w // 2)
    else:
        pt = (height // 3 << 16) | (width // 2)
    for msg, buttons in [(0x200, 0), (0x201, 1), (0x200, 1), (0x202, 0)]:
        send(msg, buttons, pt)
    time.sleep(0.12)
    for code in (0x57, 0x20):
        send(0x100, code, (user.MapVirtualKeyW(code, 0) << 16) | 1)
    send(0x101, 0x20, (user.MapVirtualKeyW(0x20, 0) << 16) | 0xC0000001)
    wait(lambda: any(r[3:] == (1, 1) for r in events(folder)), "W 和 Space 同步进入脚本")
    wait(lambda: sum(r[3] for r in events(folder)) >= 12, "按住 W 跨过至少十二步")
    # 不给 W 合成抬键，要求切换焦点本身释放按键。
    activate(hwnd)
    click(260, 19)
    wait(lambda: events(folder)[-1][3:] == (0, 0), "离开游戏后按键清空")
    click(pause, 19)
    active_ns = time.monotonic_ns() - start_ns
    paused = len(events(folder))
    first, status = capture("paused", paused)
    for size_now in ((width - 48, height - 32), size):
        resize_client(hwnd, size_now, wait, frame)
        time.sleep(0.15)
    if separate:
        activate(target)
        activate(hwnd)
    assert capture("repaint", paused) == (first, status)
    assert len(events(folder)) == paused, "暂停重绘推进了固定步"
    manual = []
    for i in range(1, 5):
        click(step, 19)
        wait(lambda: len(events(folder)) >= paused + i, "手动单步")
        current, now = capture(f"step-{i}", paused + i)
        manual.append(len(events(folder)))
        assert manual[-1] == paused + i, "一次点击执行了多个固定步"
        assert status != now, "主窗步号没有更新"
        if i % 2:
            assert all(a != b for a, b in zip(first, current)), "有视口仍停在上一步"
        else:
            assert current == first, "方块回到原位后图像不同"
        status = now
    click(pause, 19)
    wait(lambda: len(events(folder)) > paused + 6, "恢复后继续更新")
    click(play, 19)
    click(260, 19)
    capture("stop")
    records = events(folder)
    for suffix in ("", "-game") if separate else ("",):
        before = folder / f"edit{suffix}.png"
        after = folder / f"stop{suffix}.png"
        with Image.open(before) as a, Image.open(after) as b:
            assert a.size == b.size and a.tobytes() == b.tobytes(), f"{after.name} 没有恢复编辑画面"
    stats = dict(width=width, separate=separate, paused=paused, active_ns=active_ns,
                 manual=manual, stopped=len(records))
    verify(records, stats)
    time.sleep(0.18)
    assert events(folder) == records
    (folder / "steps.json").write_text(json.dumps(stats), encoding="utf8")
    if separate:
        assert owner(target) == pid
        if not user.PostMessageW(target, 0x10, 0, 0):
            raise ct.WinError(ct.get_last_error())
        wait(lambda: "Game" not in find(pid), "收回独立窗口")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exe", type=Path)
    parser.add_argument("out", type=Path)
    args = parser.parse_args()
    configure_display()
    user.GetForegroundWindow.restype = win.HWND
    user.SetForegroundWindow.argtypes = [win.HWND]
    out = args.out.resolve()
    out.mkdir()
    exe = args.exe.resolve(strict=True)
    for size in [(1280, 720), (1440, 900), (1920, 1080)]:
        for separate in (False, True):
            folder = out / f"{size[0]}-{'dual' if separate else 'single'}"
            folder.mkdir()
            root = project(folder / "Project")
            before = snapshot(root)
            run(exe, folder, root, False, exercise=partial(exercise, size, separate))
            assert snapshot(root) == before, "试玩写入了工程"
            stats = json.loads((folder / "steps.json").read_bytes())
            verify(events(folder), stats)
            print(stats, flush=True)
