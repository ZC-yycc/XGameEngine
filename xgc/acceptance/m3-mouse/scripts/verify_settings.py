"""实窗检查无进度时的保存、重开、取消、重置，以及用户、游戏与预览隔离。"""
import argparse
import json
from pathlib import Path
import shutil
import subprocess
import time
import uuid

from verify import SOURCE, U, XGC, require, sha, write
from verify_close import test_window


def snapshot(root):
    return {str(p.relative_to(root)): sha(p) for p in root.rglob("*") if p.is_file()}


def settings(home, game_id):
    path = home / "XGC" / "Player" / game_id / "settings.json"
    return json.loads(path.read_text(encoding="utf8"))


def wait_for_language(read, language, guard):
    """首次写入和原子替换都可能晚于点击。只读正式配置，不重发输入。"""
    deadline = time.monotonic() + 15
    while True:
        guard()
        try:
            saved = read()
            if saved["language"] == language:
                return saved
        except FileNotFoundError:
            pass
        require(time.monotonic() < deadline, f"等待 {language} 写入设置超时")
        time.sleep(0.15)


def operate(exe, home, game, steps, preview=False):
    caption = "XGC Editor" if preview else "XGC Player"
    with test_window(exe, home, game, caption=caption) as (proc, hwnd, guard, post, click):
        if preview:
            click(415, 55)  # Play
            click(497, 55)  # Pause
            click(576, 55)  # Step
            click(637, 55)  # Stop
        else:
            steps = ["\x1b", *steps]
        for step in steps:
            if isinstance(step, tuple):
                click(*step)
            elif callable(step):
                step(guard)
            else:
                guard()
                vk = ord(step)
                key = 1 | (U.MapVirtualKeyW(vk, 0) << 16)
                require(U.PostMessageW(hwnd, 0x100, vk, key) and
                        U.PostMessageW(hwnd, 0x101, vk, key | 0xC0000000), "按键投递失败")
                time.sleep(0.5)
        post(0x10)
        require(proc.wait(timeout=10) == 0, "退出失败")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    parser.add_argument("--bin", type=Path, default=XGC / "target/debug")
    args = parser.parse_args()
    out = args.out.resolve()
    require(not out.is_relative_to(SOURCE.resolve()), "输出必须在样例以外")
    out.mkdir(parents=True, exist_ok=False)
    editor, player, cli = [args.bin.resolve() / name for name in
                           ("xgc-editor.exe", "xgc-player.exe", "xgc.exe")]
    source = out / "Harbor"
    package = out / "Pack"
    other = out / "Other"
    a, b = out / "A", out / "B"
    a.mkdir()
    b.mkdir()
    shutil.copytree(SOURCE, source)
    subprocess.run([cli, "pack", source, package], cwd=out, check=True)
    game_id = json.loads((package / "cook.json").read_text(encoding="utf8"))["runtime"]["game_id"]
    # 只变更副本身份，模拟同名、同内容的另一款游戏。
    shutil.copytree(source, other)
    second = uuid.uuid4().hex
    manifest = other / "project.xgc"
    text = manifest.read_text(encoding="utf8")
    require(text.count(game_id) == 1, "工程与包的游戏身份不一致")
    manifest.write_text(text.replace(game_id, second), encoding="utf8")
    before = [snapshot(folder) for folder in (source, package, other)]

    save, reset, cancel = (884, 620), (426, 620), (720, 620)
    defaults = dict(version=1, language="zh-CN", volume=100, quality=None, bindings=[])
    actions = [dict(target={"Action": "Interact"}, key="KeyJ"),
               dict(target={"Positive": "MoveX"}, key="KeyL")]
    expected = dict(defaults, language="ru", quality="Low", bindings=actions)
    operate(player, a, package, [(865, 264), (556, 474), (895, 98), (742, 98), (710, 204), "J", (710, 317), "L", save])
    require(settings(a, game_id) == expected, "初次保存的语言、画质、动作或轴不符")
    operate(player, a, source, [reset, cancel, "\x1b", save])
    require(settings(a, game_id) == expected, "原生工程重开或取消时丢失覆盖项")
    require(snapshot(source) == before[0], "播放器改写了原生工程")
    preview = a / "XGC" / "Preview" / game_id / "settings.json"
    require(not preview.exists(), "玩家操作写入了试玩分区")
    operate(editor, a, source, [], preview=True)
    # 编辑器以可编辑方式打开工程，允许它首次创建空的进程锁。玩家包始终逐文件比对。
    lock = source / ".xgc-project.lock"
    if lock.is_file() and lock.name not in before[0]:
        require(lock.read_bytes() == b"", "工程锁包含额外数据")
        before[0][lock.name] = sha(lock)
    require(not preview.exists(), "编辑器试玩不应创建设置文件")
    require(settings(a, game_id) == expected, "编辑器改写了玩家设置")
    # 同一进程反复打开，逐项核对每次保存后的磁盘语言及其余默认项。
    def check_language(code):
        def check(guard):
            saved = wait_for_language(lambda: settings(b, game_id), code, guard)
            require(saved == dict(defaults, language=code), f"{code} 保存异常")
        return check

    steps = []
    for index, code in enumerate(["zh-TW", "en", "ja", "ko", "ru", "zh-CN"]):
        if index:
            steps.append("\x1b")
        slot = (index + 1) % 6
        steps.extend([(416 + 224 * (slot % 3), 207 + 57 * (slot // 3)), save, check_language(code)])
    operate(player, b, package, steps)
    operate(player, a, other, [save])
    require(settings(b, game_id) == settings(a, second) == defaults, "跨游戏或跨用户污染")
    require(settings(a, game_id) == expected, "另一进程修改了原设置")
    operate(player, a, package, [reset, save])
    require(settings(a, game_id) == defaults and not preview.exists(),
            "恢复默认设置失败或污染预览")
    require(not list(out.rglob("Saves")), "无进度时创建了存档目录")
    for expected_files, folder in zip(before, (source, package, other)):
        actual = snapshot(folder)
        changes = [key for key in actual.keys() | expected_files.keys()
                   if actual.get(key) != expected_files.get(key)]
        require(not changes, f"{folder.name} 文件发生改变 {changes}")
    write(out / "results.json", dict(editor=sha(editor), player=sha(player), game_id=game_id,
                                     second=second, saved=expected, reset=defaults, preview_written=preview.exists()))
    print("settings: OK", out)


if __name__ == "__main__":
    main()
