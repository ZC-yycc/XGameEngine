"""正式窗口的试玩控制。只向本次启动的窗口投递，不移动桌面指针。"""
import argparse
from pathlib import Path
import time
from PIL import ImageGrab
from verify_input import owner
from verify_entry import ct, find, run, user, win


def exercise(hwnd, folder, wait, click, frame, post):
    if user.GetDpiForWindow(hwnd) != 96:
        raise RuntimeError("像素坐标组需要主屏为 96 DPI")

    def resized(size):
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

    def capture(name):
        time.sleep(0.22)
        im = frame()
        assert im.size == size
        im.save(folder / f"{width}-{name}.png")
        return im

    def status(im):
        return im.crop((8, height - 26, 185, height - 6)).tobytes()

    def shortcut(*codes):
        def key(vk, down):
            data = (user.MapVirtualKeyW(vk, 0) << 16) | 1
            return (0x100, vk, data) if down else (0x101, vk, data | 0xC0000000)

        post(*(key(k, True) for k in codes), *(key(k, False) for k in reversed(codes)))

    def focus(image):
        # 步号位数随帧率变化。只比对右侧是否有焦点提示和提示的占用宽度。
        line = image.crop((314, height - 25, 680, height - 5)).convert("L")
        return line.point(lambda n: 255 if n > 120 else 0).getbbox()

    def moving():
        before = status(frame())
        wait(lambda: status(frame()) != before, "正在运行的步数改变")

    for size in [(1280, 720), (1440, 900), (1920, 1080)]:
        width, height = size
        resized(size)
        play, pause, step, sound = [width - x for x in (608, 510, 415, 325)]
        # 先后都点击同一块非交互式标题，避免比较不同按钮的键盘焦点框。
        click(260, 19)
        edit = capture("edit")
        assert edit.getpixel((2, height - 1)) == (31, 35, 42), "客户区底边未完整采集"
        tab = (round(width * 0.2) + 125, 42)
        active = (37, 76, 117)
        assert edit.getpixel(tab) != active
        click(play, 19)
        wait(lambda: frame().getpixel(tab) == active, "进入 Game")
        moving()
        playing = capture("running")
        owned = focus(playing)
        assert owned and owned[2] > 156, "Play 未显示 Game 输入归属及释放快捷键"
        shortcut(0x10, 0x1B)
        released = capture("released")
        assert focus(released) and focus(released)[2] < 150, "Shift+Esc 未释放输入"
        click(width // 2, height // 3)
        assert focus(capture("recaptured"))[2] > 156, "点击 Game 未重新获得焦点"
        click(260, 19)
        assert focus(capture("editor"))[2] < 150, "点击工具区未释放输入"
        click(width // 2, height // 3)
        assert focus(frame())[2] > 156
        print(f"width={width} release recapture editor game", flush=True)
        # 在 Game 持有焦点时把同一窗口的 F11 交给工作区，恢复后图像仍能命中。
        shortcut(0x7A)
        maximized = capture("maximized")
        assert maximized.getpixel((10, 42)) == active and maximized.getpixel(tab) != active
        shortcut(0x7A)
        wait(lambda: frame().getpixel(tab) == active, "恢复 Game 面板")
        assert focus(frame())[2] > 156
        # Ctrl+Shift+P 必须从 Game 到达试玩控制一次，同时清空游戏端按键。
        shortcut(0x11, 0x10, 0x50)
        frozen = capture("shortcut")
        time.sleep(0.25)
        assert status(frozen) == status(frame()) and not focus(frozen), "组合键未暂停"
        click(pause, 19)
        moving()
        click(pause, 19)
        paused = capture("paused")
        time.sleep(0.27)
        assert status(frame()) == status(paused), "暂停后步数仍在变化"
        click(step, 19)
        advanced = capture("step")
        assert status(advanced) != status(paused), "单步没有推进"
        time.sleep(0.27)
        assert status(frame()) == status(advanced), "单步后没有保持暂停"
        click(sound, 19)
        muted = capture("muted")
        box = (sound - 42, 8, sound + 42, 30)
        assert muted.crop(box).tobytes() != advanced.crop(box).tobytes()
        # 按钮获得焦点也会改变外观，同时检查状态栏中的 Muted 和暂停步号。
        tail = (302, height - 26, width - 20, height - 6)
        normal = advanced.crop(tail).tobytes()
        assert muted.crop(tail).tobytes() != normal and status(muted) == status(advanced)
        click(sound, 19)
        wait(lambda: frame().crop(tail).tobytes() == normal, "解除静音")
        assert status(frame()) == status(advanced)
        click(pause, 19)
        moving()
        click(play, 19)
        wait(lambda: frame().getpixel(tab) != active, "返回 Scene")
        click(260, 19)
        stopped = capture("stopped")
        assert stopped.tobytes() == edit.tobytes(), "停止后未恢复同一份编辑画面"
        print(f"width={width} play pause step mute resume stop restored", flush=True)


    # 把同一个 Game 页签拖到主窗右侧，检查两个原生客户区之间的真实焦点变化。
    width, height = size = (1280, 720)
    resized(size)
    click(width - 608, 19)
    moving()
    start, end = (54 << 16) | 354, (240 << 16) | 1400
    post((0x200, 0, start), (0x201, 1, start), (0x200, 1, end), (0x202, 0, end))
    pid = owner(hwnd)
    floating = wait(lambda: find(pid).get("Game"), "Game 独立浮窗")
    user.GetForegroundWindow.restype = win.HWND
    user.SetForegroundWindow.argtypes = [win.HWND]

    def activate(target):
        # 只允许在本次启动的两个窗口之间切换，不抢回其他进程的前台。
        assert owner(target) == pid and user.GetForegroundWindow() in (hwnd, floating)
        if user.GetForegroundWindow() != target:
            if not user.SetForegroundWindow(target):
                raise RuntimeError("无法在本次编辑器进程内切换焦点")
            wait(lambda: user.GetForegroundWindow() == target, "焦点转移到目标窗口")
        time.sleep(0.2)

    def forward(message, key=0, data=0):
        assert owner(floating) == pid
        if not user.PostMessageW(floating, message, key, data):
            raise ct.WinError(ct.get_last_error())

    def click_game():
        pos = (100 << 16) | 120
        for msg, value in [(0x200, 0), (0x201, 1), (0x200, 1), (0x202, 0)]:
            forward(msg, value, pos)

    activate(floating)
    click_game()
    first = capture("floating")
    assert focus(first)[2] > 156, "浮窗中点击 Game 未取得输入"
    ImageGrab.grab(window=floating).save(folder / "game.png")
    moving()
    # 按住 W 后返回主窗，不在主窗合成任何按键。
    payload = (user.MapVirtualKeyW(0x57, 0) << 16) | 1
    forward(0x100, 0x57, payload)
    time.sleep(0.1)
    activate(hwnd)
    assert focus(capture("returned"))[2] < 150, "主窗取得焦点后 Game 仍持有输入"
    activate(floating)
    assert focus(frame())[2] < 150, "浮窗重获系统焦点不能自动重新接管输入"
    click_game()
    wait(lambda: focus(frame())[2] > 156, "浮窗重新点击取得输入")
    forward(0x10)
    wait(lambda: "Game" not in find(pid), "关闭并收回浮窗")
    assert focus(capture("recalled"))[2] < 150, "收回浮窗后未释放输入"
    click(width - 608, 19)
    assert not focus(capture("ended")), "停止试玩后仍显示输入目标"
    print("Game detached captured released recaptured recalled stopped", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exe", type=Path)
    parser.add_argument("out", type=Path, help="使用全新的临时目录")
    args = parser.parse_args()
    user.SetThreadDpiAwarenessContext(-4)
    user.ClientToScreen.argtypes = [win.HWND, ct.POINTER(win.POINT)]
    user.GetWindowRect.argtypes = [win.HWND, ct.POINTER(win.RECT)]
    user.GetClientRect.argtypes = [win.HWND, ct.POINTER(win.RECT)]
    user.SetWindowPos.argtypes = [win.HWND, win.HWND, *([ct.c_int] * 4), win.UINT]
    out = args.out.resolve()
    out.mkdir()
    run(args.exe.resolve(strict=True), out, None, False, exercise=exercise)
