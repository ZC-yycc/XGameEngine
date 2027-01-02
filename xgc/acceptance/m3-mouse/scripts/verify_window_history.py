"""在同一份 TAA 夹具上从正式主窗和独立 Game 窗口观察遮挡关系。"""
import argparse
from functools import partial
from pathlib import Path
import shutil
import time

from PIL import ImageGrab
from verify_entry import configure_display, ct, find, owner, resize_client, run, user
from verify_projects import snapshot


def exercise(size, hwnd, folder, wait, click, frame, post):
    pid = owner(hwnd)
    width, height = size
    assert user.GetDpiForWindow(hwnd) == 96
    resize_client(hwnd, size, wait, frame)
    click(260, 19)
    time.sleep(0.25)
    start = (54 << 16) | (round(width * 0.2) + 98)
    end = (240 << 16) | (width + 120)
    post((0x200, 0, start), (0x201, 1, start), (0x200, 1, end), (0x202, 0, end))
    game = wait(lambda: find(pid).get("Game"), "独立 Game 窗口")
    assert game != hwnd and user.GetDpiForWindow(game) == 96

    # HWND 出现时首次呈现可能尚未完成。
    time.sleep(0.45)

    def control(offset):
        click(width - offset, 19)
        post((0x200, 0, (19 << 16) | 260))
        time.sleep(0.18)

    def capture(name, blue, previous=None):
        last = None

        def visible():
            nonlocal last
            time.sleep(0.12)
            if owner(game) != pid:
                raise RuntimeError("浮窗归属改变")
            main = frame().convert("RGB")
            preview = ImageGrab.grab(window=game).convert("RGB")
            assert main.size == size
            if preview.size != (520, 560):
                return None
            header = preview.getpixel((60, 12))
            if header != (37, 76, 117) or main.getpixel((2, height - 1)) != (31, 35, 42):
                return None
            if any(preview.getpixel(p) != (0, 0, 0) for p in ((10, 326), (510, 326))):
                return None
            # 从两窗观察遮挡关系，再从主窗按钮的文字和图标确认暂停切换。
            buttons = main.crop((width - 551, 7, width - 469, 30)).tobytes()
            if buttons == previous:
                return None
            a = main.getpixel((round(width * 0.48), round(height * 0.38)))
            b = preview.getpixel((preview.width // 2, (preview.height + 92) // 2))
            if last != (a, b):
                print(f"width={width} waiting={name} scene={a} game={b}", flush=True)
                last = a, b
            # 蓝色大块的边缘始终可见，中心则随远近关系改变。
            for color in (a, b, preview.getpixel((246, 310)), preview.getpixel((274, 342))):
                if (color[2] - color[0] if blue else color[0] - color[2]) <= 15:
                    return None
            edge = preview.getpixel((216, 326))
            if edge[2] - edge[0] > 15:
                return main, preview, a, b, buttons
            return None

        main, preview, a, b, buttons = wait(visible, name)
        main.save(folder / f"{name}.png")
        preview.save(folder / f"{name}-game.png")
        print(f"width={width} state={name} scene={a} game={b}", flush=True)
        return buttons

    capture("edit", False)
    for turn in (1, 2):
        control(608)
        pause = capture(f"loaded-{turn}", True)
        control(510)
        capture(f"paused-{turn}", True, pause)
        control(608)
        capture(f"stop-{turn}", False)
    if owner(game) != pid or not user.PostMessageW(game, 0x10, 0, 0):
        raise ct.WinError(ct.get_last_error())
    wait(lambda: "Game" not in find(pid), "收回浮窗")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exe", type=Path)
    parser.add_argument("project", type=Path, help="指定显卡回归新生成的双场景工程")
    parser.add_argument("out", type=Path)
    args = parser.parse_args()
    configure_display()
    source = args.project.resolve(strict=True)
    out = args.out.resolve()
    assert not out.is_relative_to(source)
    original = snapshot(source)
    out.mkdir()
    for width, height in ((1280, 720), (1440, 900), (1920, 1080)):
        folder = out / str(width)
        folder.mkdir()
        root = shutil.copytree(source, folder / "Project")
        (root / ".xgc-project.lock").touch(exist_ok=False)
        before = snapshot(root)
        run(args.exe.resolve(strict=True), folder, root, False, exercise=partial(exercise, (width, height)))
        assert snapshot(root) == before, "试玩写入了工程"
    assert snapshot(source) == original
