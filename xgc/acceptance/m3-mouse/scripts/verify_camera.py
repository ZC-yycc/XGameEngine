"""在 XGame 副本中验证原生取景、固定、返回选择和相机启用状态的保存。"""
import argparse
import copy
import json
from pathlib import Path
import shutil
import time

from verify_entry import configure_display, resize_client, run, user
from verify_projects import snapshot


SCENE = Path("scenes/showcase.json")


def expected(control, revision):
    result = copy.deepcopy(control)
    data = result["payload"]
    camera, = (x for x in data["entities"] if x["id"] == "35")
    lens, = (x for x in camera["components"] if x["component"] == 515)
    assert camera["revision"] == data["revision"] == 0
    flag = dict(lens["fields"])["active"]
    assert flag["value"] is True
    flag["value"] = revision % 2 == 0
    camera["revision"] = data["revision"] = revision
    return result


def verify(hwnd, folder, wait, click, frame, post):
    if user.GetDpiForWindow(hwnd) != 96:
        raise RuntimeError("取景复核使用 96 DPI 主屏")
    size = (1920, 1080)
    resize_client(hwnd, size, wait, frame)
    scene = folder.parent / "XGame" / SCENE
    before = scene.read_bytes()

    def capture(name):
        time.sleep(0.32)
        image = frame().convert("RGB")
        assert image.size == size
        image.save(folder / f"{name}.png")
        return image

    def picture(im):
        return im.crop((395, 106, 695, 274)).tobytes()

    def status(im):
        return im.crop((1605, 132, 1790, 156)).tobytes()

    def checked(im):
        return im.crop((1851, 370, 1892, 390)).tobytes()

    click(83, 681)
    initial = capture("camera")
    assert initial.getpixel((6, 683)) == (37, 76, 117)
    click(1616, 113)
    inspected = capture("frustum")
    area = (710, 100, 1450, 740)
    assert initial.crop(area).tobytes() != inspected.crop(area).tobytes()
    assert picture(initial) == picture(inspected)
    click(645, 86)
    click(82, 187)
    pinned = capture("pin")
    assert pinned.getpixel((6, 187)) == (37, 76, 117)
    assert picture(pinned) == picture(initial), "换选后固定的画面消失"
    click(540, 155)
    located = capture("located")
    assert located.getpixel((6, 683)) == (37, 76, 117)
    assert status(located) == status(initial)
    click(683, 86)
    assert picture(capture("closed")) != picture(initial)
    click(1500, 113)
    assert picture(capture("reopened")) == picture(initial)

    click(1867, 381)
    changed = capture("changed")
    assert status(changed) != status(initial) and checked(changed) != checked(initial)
    click(1690, 18)
    undone = capture("undo")
    assert status(undone) == status(initial) and checked(undone) == checked(initial)
    click(1790, 18)
    redone = capture("redo")
    assert status(redone) == status(changed) and checked(redone) == checked(changed)
    assert scene.read_bytes() == before, "保存前磁盘场景变化"
    click(1872, 18)
    wait(lambda: scene.read_bytes() != before, "相机状态写入")
    saved = capture("saved")
    assert checked(saved) == checked(changed)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exe", type=Path)
    parser.add_argument("project", type=Path)
    parser.add_argument("control", type=Path, help="三档测试生成的未编辑场景")
    parser.add_argument("out", type=Path)
    args = parser.parse_args()
    source = args.project.resolve(strict=True)
    out = args.out.resolve()
    if out.is_relative_to(source) or not (source / SCENE).is_file():
        raise ValueError("需已准备的 XGame 与工程外新目录")
    exe = args.exe.resolve(strict=True)
    control = json.loads(args.control.read_bytes())
    expected(control, 0)
    configure_display()
    out.mkdir(parents=True)
    original = snapshot(source)
    project = shutil.copytree(source, out / "XGame", ignore=shutil.ignore_patterns(".xgc-project.lock"))
    (project / ".xgc-project.lock").touch(exist_ok=False)
    first = snapshot(project)
    for revision, name in enumerate(("disable", "enable"), 1):
        folder = out / name
        folder.mkdir()
        run(exe, folder, project, False, exercise=verify)
        after = snapshot(project)
        changed = {p for p in first.keys() | after.keys() if first.get(p) != after.get(p)}
        assert changed == {SCENE}, changed
        data = (project / SCENE).read_bytes()
        (folder / "saved.json").write_bytes(data)
        assert json.loads(data) == expected(control, revision), "除 active 和修订号外存在其他差异"
        assert snapshot(source) == original, "验收输入被改写"
        print(f"{name} id=35 revision={revision} active={revision == 2} source={len(original)} unchanged")


if __name__ == "__main__":
    main()
