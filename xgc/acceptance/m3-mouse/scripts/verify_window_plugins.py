"""用可信样例复验启动授权在编辑、试玩、停止、退出与只读入口之间的边界。"""
import argparse
from functools import partial
import os
from pathlib import Path
import shutil
import subprocess
import time

from PIL import Image, ImageChops
from verify_entry import configure_display, owner, resize_client, run, user
from verify_native_play import SCENE, lifecycle, require, sample_loaded, trust_pair
from verify_projects import snapshot


def readonly(exe, folder, project, grant, size):
    def check(name, *args):
        env = dict(os.environ, LOCALAPPDATA=str(folder), APPDATA=str(folder),
                   XDG_STATE_HOME=str(folder), TEMP=str(folder), TMP=str(folder))
        proc = subprocess.run([exe, *args], cwd=folder, env=env, capture_output=True,
                              timeout=60, creationflags=subprocess.CREATE_NO_WINDOW)
        log = (proc.stdout + proc.stderr).decode("utf8")
        require(grant not in log and "native:" not in log, "只读入口泄露授权或启动了脚本")
        (folder / f"{name}.log").write_text(log, encoding="utf8")
        require(proc.returncode == 0, f"只读入口失败 {name}")
        return proc.stdout

    pair = ["--trust-native-plugin", grant]
    require(check("plain", project, "--headless") == check("release", project, "--headless", *pair),
            "授权不应改变无头检查")
    w, h = size
    for name, extra in [("plain-shot", []), ("explicit-shot", pair)]:
        check(name, project / SCENE, "--ui-shot", folder / f"{name}.png",
              "--ui-size", f"{w}x{h}", *extra)
    with Image.open(folder / "plain-shot.png") as a, Image.open(folder / "explicit-shot.png") as b:
        require(a.size == b.size == size and a.tobytes() == b.tobytes(), "截图受到授权影响")


def exercise(size, mode, hwnd, folder, wait, click, frame, post):
    w, h = size
    pid = owner(hwnd)
    require(user.GetDpiForWindow(hwnd) == 96, "请在 96 DPI 主屏复验")
    resize_client(hwnd, size, wait, frame)
    click(260, 19)
    time.sleep(0.25)

    def guard():
        require(owner(hwnd) == pid, "编辑器窗口归属改变")

    def check(label, loaded, count):
        guard()
        require(sample_loaded(pid, guard) == loaded, f"{label} 插件装载状态错误")
        log = (folder / "launch.log").read_text(encoding="utf8")
        require(log.count("native: ") == count, f"{label} 生命周期错误")
        picture = frame().convert("RGB")
        require(picture.size == size, "客户区大小异常")
        picture.save(folder / f"{label}.png")
        print(folder.name, label, "loaded", loaded, "events", count, flush=True)
        return picture

    def control(offset):
        click(w - offset, 19)
        post((0x200, 0, (19 << 16) | 260))
        time.sleep(0.2)

    def view(image):
        return image.crop((0, 38, w, h - 31)).tobytes()

    def step_text(image):
        return image.crop((8, h - 26, 212, h - 5)).tobytes()

    def reject(resident, count):
        denial = check("denied", resident, count)
        require(view(denial) == view(edit), "拒载后离开了编辑画面")
        strip = denial.crop((0, h - 30, w, h))
        require(sum(n for n, (r, g, b) in strip.getcolors(w * 30) if r > 215 and g < 175 and b < 175) > 20,
                "未显示拒载诊断")

    edit = check("edit", False, 0)
    if mode in ("allowed", "changed"):
        # 选择原生脚本实际移动的 RustBobber，核对 Inspector 与游戏机位分别变化。
        click(68, 135)
        click(260, 19)
        selected = check("selected", False, 0)
        label = (round(w * 0.77), 70, w - 16, 95)
        require(edit.crop(label).tobytes() != selected.crop(label).tobytes(), "未选中运行实体")
        edit = selected
    control(608)
    if mode == "project":
        # 发布启动器指向完整 XGame。默认场景无 Bobber，不能把 DLL 驻留当作回调证据。
        play = check("play", True, 0)
        require(view(play) != view(edit), "默认场景未进入试玩")
        control(608)
        require(view(check("stop", True, 0)) == view(edit), "默认场景未恢复")
        return
    if mode not in ("allowed", "changed"):
        reject(False, 0)
        return

    def events(n):
        wait(lambda: (folder / "launch.log").read_bytes().count(b"native: ") >= n, f"回调 {n}")

    events(1)
    play = check("play", True, 1)
    control(510)
    paused = check("paused", True, 1)
    require(view(play) != view(edit) and step_text(paused) != step_text(play), "未进入暂停")
    time.sleep(0.25)
    still = frame().convert("RGB")
    require(step_text(still) == step_text(paused) and view(still) == view(paused), "暂停仍推进")
    control(415)
    step = check("step", True, 1)
    game = (round(w * 0.23), 128, round(w * 0.73), round(h * 0.66))
    require(step_text(step) != step_text(paused)
            and step.crop(game).tobytes() != paused.crop(game).tobytes(), "单步未推进游戏画面")
    control(510)
    resumed = check("resumed", True, 1)
    require(step_text(resumed) != step_text(step)
            and resumed.crop(game).tobytes() != step.crop(game).tobytes(), "恢复后未推进游戏画面")
    position = (round(w * 0.77), 164, w - 16, 213)
    require(paused.crop(position).tobytes() != step.crop(position).tobytes(),
            "原生脚本移动时检查器没有更新位置")
    control(608)
    events(2)
    # Windows 宿主有意保留已运行的 DLL 至进程退出。Stop 必须销毁实例并停止回调。
    stopped = check("stop", True, 2)
    require(view(edit) == view(stopped), "停止后编辑视图改变")
    if mode == "changed":
        # 只改变额外测试副本中的描述原文。DLL 已驻留，第二次 Play 仍须复验文件。
        descriptor = folder / "XGame/Plugins/behaviors.json"
        descriptor.write_bytes(descriptor.read_bytes() + b" ")
        control(608)
        reject(True, 2)
        return
    # 同一启动授权可以再次试玩，第二轮通过关窗触发销毁。
    control(608)
    events(3)
    check("replay", True, 3)


def verify(args):
    configure_display()
    exe = args.exe.resolve(strict=True)
    source, out = args.project.resolve(strict=True), args.out.resolve()
    require(not out.is_relative_to(source), "请在源工程外创建输出")
    grant = trust_pair(source, args.trust_file)
    other = ("0" if grant[0] != "0" else "1") + grant[1:]
    before = snapshot(source)
    out.mkdir()
    for size, denial, grants in [((1280, 720), "missing", []),
                                 ((1440, 900), "mismatch", [other]),
                                 ((1920, 1080), "duplicate", [grant, grant])]:
        cases = [(denial, grants), ("allowed", [grant])]
        if size[0] == 1440:
            cases.extend([("project", [grant]), ("changed", [grant])])
        for mode, pairs in cases:
            folder = out / f"{size[0]}-{mode}"
            folder.mkdir()
            project = shutil.copytree(source, folder / "XGame")
            (project / ".xgc-project.lock").touch(exist_ok=True)
            initial = snapshot(project)
            allowed = mode == "allowed"
            if allowed:
                readonly(exe, folder, project, grant, size)
                require(snapshot(project) == initial, "只读命令写入了工程")
            target = project if mode == "project" else project / SCENE
            run(exe, folder, target, False, exercise=partial(exercise, size, mode), grants=pairs)
            log = (folder / "launch.log").read_text(encoding="utf8")
            require(grant not in log and other not in log, "日志泄露了授权")
            lifecycle(log, {"allowed": 2, "changed": 1}.get(mode, 0))
            after = snapshot(project)
            if mode == "changed":
                file = Path("Plugins/behaviors.json")
                require((project / file).read_bytes() == (source / file).read_bytes() + b" ",
                        "描述与故障注入结果不符")
                del initial[file], after[file]
            require(after == initial, "编辑器写入了工程")
            if allowed:
                with Image.open(folder / "edit.png") as a, Image.open(folder / "plain-shot.png") as b:
                    require(ImageChops.difference(a.convert("RGB"), b.convert("RGB")).getbbox() is None,
                            "实窗初始画面与只读截图不同")
    require(snapshot(source) == before, "原样例已改变")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("exe", "project", "trust_file", "out"):
        parser.add_argument(name, type=Path)
    verify(parser.parse_args())
