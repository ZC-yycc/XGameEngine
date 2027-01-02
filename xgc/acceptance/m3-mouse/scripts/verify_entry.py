"""从正式入口验证原生窗口、个人布局命令与安全退出，只投递到自己的进程。"""
import argparse
import json
import os
import shutil
from pathlib import Path
import subprocess
import time
from PIL import ImageGrab
from verify_input import callback, ct, owner, user, win

user.IsWindowVisible.argtypes = [win.HWND]
user.GetDpiForWindow.argtypes = [win.HWND]


def configure_display():
    user.SetThreadDpiAwarenessContext(-4)
    user.ClientToScreen.argtypes = [win.HWND, ct.POINTER(win.POINT)]
    user.GetWindowRect.argtypes = [win.HWND, ct.POINTER(win.RECT)]
    user.GetClientRect.argtypes = [win.HWND, ct.POINTER(win.RECT)]
    user.SetWindowPos.argtypes = [win.HWND, win.HWND, *([ct.c_int] * 4), win.UINT]


def resize_client(hwnd, size, wait, frame):
    outer = win.RECT()
    inner = win.RECT()
    if not user.GetWindowRect(hwnd, ct.byref(outer)) or not user.GetClientRect(hwnd, ct.byref(inner)):
        raise ct.WinError(ct.get_last_error())
    w = size[0] + outer.right - outer.left - inner.right
    h = size[1] + outer.bottom - outer.top - inner.bottom
    # 采集会裁掉延伸到屏外的像素。把本窗口的客户区对齐主屏左上角，保持层级。
    origin = win.POINT()
    if not user.ClientToScreen(hwnd, ct.byref(origin)):
        raise ct.WinError(ct.get_last_error())
    x, y = outer.left - origin.x, outer.top - origin.y
    if not user.SetWindowPos(hwnd, None, x, y, w, h, 0x14):
        raise ct.WinError(ct.get_last_error())
    wait(lambda: frame().size == size, f"客户区 {size}")


def find(pid):
    result = {}

    @callback
    def visit(hwnd, unused):
        if owner(hwnd) == pid and user.IsWindowVisible(hwnd):
            text = ct.create_unicode_buffer(128)
            if user.GetWindowTextW(hwnd, text, len(text)):
                result[text.value] = hwnd
        return True

    if not user.EnumWindows(visit, 0):
        raise ct.WinError(ct.get_last_error())
    return result


def run(exe, root, project, restart, *, exercise=None, grants=()):
    layout = root / "XGC/Editor/layout.json"
    mode = "restart" if restart else "launch"
    path = root / f"{mode}.log"
    command = [str(exe)] + ([str(project)] if project else [])
    for grant in grants:
        command.extend(("--trust-native-plugin", grant))
    env = dict(os.environ, LOCALAPPDATA=str(root), APPDATA=str(root),
               XDG_STATE_HOME=str(root), TEMP=str(root), TMP=str(root))
    with path.open("xb") as stream:
        proc = subprocess.Popen(command, cwd=root, env=env, stdout=stream,
                                stderr=subprocess.STDOUT, creationflags=subprocess.CREATE_NO_WINDOW)

    def wait(test, title):
        limit = time.monotonic() + 25
        while time.monotonic() < limit and proc.poll() is None:
            if result := test():
                return result
            time.sleep(0.04)
        raise RuntimeError(f"未出现 {title}，返回 {proc.poll()}\n{path.read_text(encoding='utf8', errors='replace')}")

    def post(*messages):
        if proc.poll() is not None or owner(hwnd) != proc.pid:
            raise RuntimeError("编辑器窗口归属改变")
        for message, wparam, lparam in messages:
            if not user.PostMessageW(hwnd, message, wparam, lparam):
                raise ct.WinError(ct.get_last_error())

    def send(message, wparam=0, lparam=0):
        post((message, wparam, lparam))
        time.sleep(0.09)

    def press(pos):
        return (0x200, 0, pos), (0x201, 1, pos)

    def release(pos):
        # 桌面鼠标未跟随合成输入，系统可能已经报告离窗。松手事件不携带坐标，
        # 必须先报告当前落点。按键只发一次。
        return (0x200, 1, pos), (0x202, 0, pos)

    def click(x, y):
        pos = round(y * scale) << 16 | round(x * scale)
        post(*press(pos), *release(pos))
        time.sleep(0.09)

    def key(code):
        payload = (user.MapVirtualKeyW(code, 0) << 16) | 1
        send(0x100, code, payload)
        send(0x101, code, payload | 0xC0000000)

    def frame():
        if proc.poll() is not None or owner(hwnd) != proc.pid:
            raise RuntimeError("编辑器已退出")
        return ImageGrab.grab(window=hwnd)

    def menu():
        # 核对菜单右侧四个空白位置。未弹出时不能把同色的 Scene 页签当作菜单。
        im = frame()
        column = [im.getpixel((round(277 * scale), round((45 + 26 * i) * scale)))
                  for i in range(4)]
        active = (37, 76, 117)
        if column.count(active) == 1 and column.count((39, 44, 53)) == 3:
            return column.index(active)
        return None

    def choose(index):
        click(157, 19)
        wait(lambda: menu() is not None, "Layout 菜单展开")
        key(0x24)
        for _ in range(index):
            key(0x28)
        wait(lambda: menu() == index, f"菜单选中第 {index+1} 项")
        key(13)
        wait(lambda: menu() is None, "Layout 菜单关闭")

    def save():
        # 存储层对相同字节跳过替换。移开本次测试已有的个人文件，要求窗口重新写出内存布局。
        if layout.exists():
            number = len(list(root.glob("before-*.json")))
            layout.rename(root / f"before-{mode}-{number}.json")
        choose(0)
        wait(layout.is_file, "布局写入")
        return json.loads(layout.read_bytes())

    def edit():
        # 固定的 XGame 验收工程。只对新建的副本操作，采集自己窗口的客户区。
        scene = project / "scenes/showcase.json"
        before = scene.read_bytes()

        def capture(name):
            time.sleep(0.35)
            im = frame()
            assert im.size == (1280, 720) and scale == 1, "此组坐标需要 1280×720 的 96 DPI 客户区"
            im.save(root / f"{name}.png")
            return im

        field = (1045, 205, 1090, 219)

        def drag(previous, *, switch=False):
            start, end = (211 << 16) | 1090, (211 << 16) | 1110
            value = previous.crop(field).tobytes()
            post(*press(start), (0x200, 1, end))
            # 先核实按住时出现预览，区分没有开始拖动和松手后丢失修改。
            wait(lambda: frame().crop(field).tobytes() != value, "X 拖动预览")
            if switch:
                game = (54 << 16) | 354
                post(*release(end), *press(game), *release(game))
            else:
                post(*release(end))

        capture("ready")
        click(48, 19)
        capture("picker")
        key(27)
        original = capture("dismissed")
        drag(original)
        edited = capture("changed")
        assert edited.crop(field).tobytes() != original.crop(field).tobytes(), "首次拖动未改变 X"
        click(354, 54)
        capture("game")
        click(281, 54)
        view = capture("scene")
        prompt = (990, 692, 1276, 717)
        status = view.crop(prompt).tobytes()
        send(0x10)
        wait(lambda: frame().crop(prompt).tobytes() != status, "关闭确认按钮")
        capture("dirty")
        click(1045, 705)
        click(1052, 18)
        capture("undo")
        click(1150, 18)
        capture("redo")
        assert before == scene.read_bytes(), "保存之前写入场景"
        click(1241, 18)
        wait(lambda: scene.read_bytes() != before, "保存场景")
        saved = capture("saved")
        data = json.loads(scene.read_bytes())["payload"]
        assert data["revision"] == 1 and len(data["entities"]) == 24
        changed = [e for e in data["entities"] if e["revision"]]
        assert len(changed) == 1 and changed[0]["id"] == "12" and changed[0]["revision"] == 1
        fields = next(c["fields"] for c in changed[0]["components"] if c["component"] == 257)
        x, y, z = dict(fields)["position"]["value"]
        assert abs(x - 0.2) < 1e-7 and y == -0.5 and z == 0
        print(f"entity=12 revision=1 position={x},{y},{z}")

        # 抬键后立即点另一个控件，期间不截图、不等待。一次撤销必须回到保存点。
        disk = scene.read_bytes()
        click(48, 19)
        wait(lambda: frame().getpixel((277, 72)) == (22, 26, 32), "面板检索")
        key(27)
        drag(saved, switch=True)
        rapid = capture("rapid")
        value = saved.crop(field).tobytes()
        changed = rapid.crop(field).tobytes() != value
        game = rapid.getpixel((390, 42)) == (37, 76, 117)
        print(f"rapid edited={changed} game={game}")
        assert changed and game, "紧接松手的点击必须保留数值修改并切换到 Game"
        click(1052, 18)
        restored = capture("rapid-undo")
        assert restored.crop(field).tobytes() == value, "一次撤销未回到保存值"
        assert scene.read_bytes() == disk, "快速切页或撤销改写了场景"

    try:
        hwnd = wait(lambda: find(proc.pid).get("XGC Editor"), "主窗口")
        scale = user.GetDpiForWindow(hwnd) / 96
        wait(lambda: frame().getpixel((round(112 * scale), round(2 * scale))) == (31, 35, 42),
             "首次呈现工具栏")
        if exercise is not None:
            exercise(hwnd, root, wait, click, frame, post)
        elif project:
            edit()
        elif restart:
            before = json.loads(layout.read_bytes())
            reopened = save()
            assert reopened == before, "退出再打开后个人布局不同"
        else:
            assert not layout.exists(), "启动写入了布局"
            default = save()
            choose(3)
            debug = save()
            assert debug != default, "调试预设未生效"
            choose(2)
            choose(1)
            time.sleep(0.4)
            loaded = save()
            assert loaded == debug, "加载没有恢复保存的预设"
        send(0x10)
        code = proc.wait(timeout=15)
        if code:
            raise RuntimeError(f"编辑器返回 {code}")
        print(f"{mode} dpi={round(scale*96)} layout={layout.is_file()} exit={code}")
    finally:
        if proc.poll() is None:
            proc.kill()
            proc.wait()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exe", type=Path)
    parser.add_argument("out", type=Path, help="新建的独立临时目录")
    parser.add_argument("--showcase", type=Path, help="从准备好的 XGame 生成专用编辑副本")
    args = parser.parse_args()
    folder = args.out.resolve()
    if args.showcase:
        source = args.showcase.resolve(strict=True)
        if folder.is_relative_to(source) or not (source / "project.xgc").is_file():
            raise ValueError("请使用独立输出和已初始化的 XGame")
    folder.mkdir()
    user.SetThreadDpiAwarenessContext(-4)
    exe = args.exe.resolve(strict=True)
    if args.showcase:
        copy = shutil.copytree(source, folder / "XGame")
        run(exe, folder, copy, False)
    else:
        for again in (False, True):
            run(exe, folder, None, again)
