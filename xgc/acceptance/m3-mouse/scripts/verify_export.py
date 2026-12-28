"""只对本次可信构建的 XGame 运行。将玩家成品搬到新位置并从无开发工具的 PATH 复验。"""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess

from verify import require, write
from verify_close import test_window
from verify_localization import capture, run
from verify_settings import settings, snapshot


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("game", type=Path)
    parser.add_argument("out", type=Path)
    args = parser.parse_args()
    game, out = args.game.resolve(), args.out.resolve()
    require(not out.is_relative_to(game), "输出必须在玩家目录外")
    receipt = json.loads((game / "game.json").read_text(encoding="utf8"))
    require(receipt["name"] == "XGame" and receipt["entry"] == "scenes/showcase.json",
            "脚本针对默认 XGame 演示场景")
    names = {"game.json", "XGame.exe", "package", "LICENSES.txt"}
    if receipt["publisher"]:
        names.add("package.sig")
    require({p.name for p in game.iterdir()} == names, "玩家目录混入额外文件")
    out.mkdir(parents=True, exist_ok=False)
    home = out / "测试用户"
    home.mkdir()
    moved = out / "搬迁后的 XGame"
    shutil.copytree(game, moved)
    before = snapshot(game)
    require(before == snapshot(moved), "搬迁副本与原件不同")
    exe = moved / "XGame.exe"
    for key in list(os.environ):
        if key.startswith(("CARGO", "RUST", "XGC_")):
            del os.environ[key]
    windows = Path(os.environ["SYSTEMROOT"])
    os.environ.update(PATH=os.pathsep.join(map(str, [windows / "System32", windows])),
                      LOCALAPPDATA=str(home), APPDATA=str(home))
    probe = subprocess.run([exe, "--verify"], cwd=home, capture_output=True, timeout=60, check=True)
    require(("verified " + receipt["package"]).encode() in probe.stdout, "启动复验未返回包摘要")
    game_id = receipt["game_id"]
    report = run(exe, None, home, game_id, None, False)
    saved = settings(home, game_id)
    with test_window(exe, home, caption="XGame") as (proc, hwnd, guard, post, _):
        capture(hwnd, guard, False, out / "restart.png")
        post(0x10)
        require(proc.wait(timeout=10) == 0, "再次启动后退出异常")
    require(saved == settings(home, game_id) and saved["language"] == "ru", "语言未保留")
    require(before == snapshot(moved) == snapshot(game), "运行改写了安装目录")
    report.update(package=receipt["package"], settings=saved, unchanged=True)
    write(out / "results.json", report)
    print("XGame 独立游戏搬迁验证完成，请核对六语截图和重启后的俄语与 J 提示。")


if __name__ == "__main__":
    main()
