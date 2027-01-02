"""正式窗口的试玩控制。只向本次启动的窗口投递，不移动桌面指针。"""
import argparse
from pathlib import Path
import time
from verify_entry import ct, run, user, win


def exercise(hwnd, folder, wait, click, frame):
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
        capture("running")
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
