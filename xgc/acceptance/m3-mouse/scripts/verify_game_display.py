"""在独立 Ridge 副本中测试正式 Game 工具栏、裁剪、平移与输入归属。"""
import argparse
from pathlib import Path
import shutil
import time

from PIL import ImageChops

from verify_entry import configure_display, resize_client, run, user
from verify_projects import snapshot


def exercise(hwnd, folder, wait, click, frame, post):
    if user.GetDpiForWindow(hwnd) != 96:
        raise RuntimeError("画幅坐标组需要主屏为 96 DPI")

    def capture(name):
        time.sleep(0.22)
        image = frame().convert("RGB")
        assert image.size == size
        image.save(folder / f"{width}-{name}.png")
        return image

    def changed(a, b, region):
        return ImageChops.difference(a.crop(region), b.crop(region)).getbbox()

    def option(x, i, name=None):
        click(left + x, 86)
        if name == "devices":
            # 只点击一次。等八行菜单都画出来再采集，避免把上一帧 Fit 当成菜单。
            def presented():
                im = frame()
                colors = [im.getpixel((left + 174, 113 + 26 * row)) for row in range(8)]
                return colors == [(37, 76, 117)] + [(39, 44, 53)] * 7

            wait(presented, "八档画幅菜单")
        if name:
            menu = capture(name)
        click(left + x, 113 + 26 * i)
        if name:
            return menu

    def middle(x, y, dx, dy):
        # 中键拖动与点击都只投递到本次编辑器，不移动桌面指针。
        start = (y << 16) | x
        end = ((y + dy) << 16) | (x + dx)
        post((0x200, 0, start), (0x207, 16, start), (0x200, 16, end),
             (0x200, 16, end), (0x208, 0, end))

    click(354, 54)
    wait(lambda: frame().getpixel((378, 42)) == (37, 76, 117), "Game")
    for size, left, right, bottom in [
        ((1280, 720), 261, 970, 489),
        ((1440, 900), 293, 1092, 615),
        ((1920, 1080), 389, 1456, 741),
    ]:
        width, height = size
        resize_client(hwnd, size, wait, frame)
        game = (left, 104, right, bottom)
        center = (left + right) // 2
        margin = (left + 450, 75, right - 3, 99)
        safe_x = left + 375
        fit = capture("fit")
        click(safe_x, 86)
        safe = capture("safe")
        assert changed(fit, safe, game), "缺少画面安全区"
        assert changed(fit, safe, margin), "缺少安全区读数"
        click(safe_x, 86)
        assert not changed(fit, capture("clear"), game), "关闭检查线后 Fit 不一致"
        scales = option(222, 4, "scales")
        assert changed(fit, scales, (left + 200, 105, left + 340, 250))
        actual = capture("actual")
        assert changed(fit, actual, game), "未显示 1:1 像素"
        click(safe_x, 86)
        inspect = capture("inspect")
        assert changed(actual, inspect, margin)
        click(safe_x, 86)
        assert not changed(actual, capture("clear-actual"), game)
        option(222, 5)
        zoom = capture("zoom")
        assert changed(actual, zoom, game)
        middle(center, 250, -80, 40)
        pan = capture("pan")
        assert changed(zoom, pan, game), "中键未平移"
        # 纹理坐标随平移移动，画面重叠区域逐像素相同。
        assert zoom.crop((left + 80, 104, right, bottom - 40)).tobytes() == pan.crop(
            (left, 144, right - 80, bottom)).tobytes(), "平移改变像素"
        option(222, 0)
        wait(lambda: not changed(fit, frame().convert("RGB"), game), "缩放、平移后恢复 Fit")
        devices = option(43, 7, "devices")
        diff = changed(fit, devices, (left + 4, 103, left + 165, 299))
        assert diff and diff[3] - diff[1] > 144, "Game 缺少八档画幅选择"
        portrait = capture("portrait")
        assert portrait.getpixel((left + 8, 240)) == (0, 0, 0)
        assert changed(fit, portrait, game)
        option(43, 0)
        final = capture("final")
        assert not changed(fit, final, game), "返回 Fit 后游戏画面没有恢复"
        for image in (safe, actual, inspect, zoom, pan, portrait, final):
            for box in [(1, 85, left - 7, bottom), (right + 8, 85, width - 2, bottom),
                        (2, bottom + 12, width - 4, height - 35)]:
                assert not changed(fit, image, box), f"画幅操作改变其他面板 {box}"
        print(f"width={width} fit safe actual zoom pan portrait restored", flush=True)


def main():
    xgc = Path(__file__).resolve().parents[3]
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin", type=Path, default=xgc / "target/debug")
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    source = xgc.parent / "projects/Dawnline"
    out = args.out.resolve()
    if out.is_relative_to(source):
        raise ValueError("输出目录不能在原工程内")
    configure_display()
    out.mkdir(parents=True)
    project = out / "Dawnline"
    original = snapshot(source)
    shutil.copytree(source, project, ignore=shutil.ignore_patterns(".xgc-project.lock"))
    (project / ".xgc-project.lock").touch(exist_ok=False)
    before = snapshot(project)
    run(args.bin.resolve(strict=True) / "xgc-editor.exe", out, project, False, exercise=exercise)
    assert snapshot(source) == original and snapshot(project) == before, "原工程或副本发生变化"
    print(f"source={len(original)} copy={len(before)} unchanged")


if __name__ == "__main__":
    main()
