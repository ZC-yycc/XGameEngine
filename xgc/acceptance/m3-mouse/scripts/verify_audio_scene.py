"""用 Windows 实窗为没有插件的跳台工程添加声源，复验入口、通关场景和交付的音频原文。"""
import argparse
from pathlib import Path
import shutil
import time

from verify import XGC, require, write
from verify_close import U, test_window
from verify_projects import FIRST, snapshot, verify
from verify_resources import components

CLIP = "Resources/Click.wav"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("project", type=Path, help="双场景验收生成的跳台工程")
    parser.add_argument("audio", type=Path, help="三档音频验收生成的工程")
    parser.add_argument("out", type=Path)
    parser.add_argument("--bin", type=Path, default=XGC / "target/debug")
    args = parser.parse_args()
    binaries = args.bin.resolve()
    source, audio, out = (p.resolve() for p in (args.project, args.audio, args.out))
    require(all(not out.is_relative_to(p) for p in (source, audio)), "输出目录不能在原工程内")
    out.mkdir(parents=True, exist_ok=False)
    before = snapshot(source), snapshot(audio)
    root, package = out / "跳台声源", out / "package"
    shutil.copytree(source, root)
    clip = root / CLIP
    require(not clip.exists(), "目标剪辑已存在")
    shutil.copyfile(audio / "Resources/Audio/Click.wav", clip)
    scene = root / FIRST
    original = components(scene, "1")
    require(set(original) == {257, 259}, "需要只有变换和名字的双场景工程")
    with test_window(binaries / "xgc-editor.exe", out, root) as (proc, hwnd, guard, post, click):
        initial = snapshot(root)
        click(89, 162)
        click(1195, 133)
        guard()
        require(U.PostMessageW(hwnd, 0x200, 0, 1195 + (250 << 16)), "无法定位组件菜单")
        require(U.PostMessageW(hwnd, 0x20A, ((-12 * 120) & 0xFFFF) << 16, 0), "无法滚动菜单")
        time.sleep(1)
        click(1172, 320)  # audio.source
        click(1154, 393)  # 选择音频
        click(420, 236)
        click(945, 545)
        click(1063, 493)  # autoplay
        require(initial == snapshot(root), "保存之前改写了工程")
        click(42, 55)
        post(0x10)
        require(proc.wait(timeout=10) == 0, "保存后未正常退出")
    current = components(scene, "1")
    sound = current.pop(770)
    require(original == current, "变换或名字发生变化")
    require(sound["clip"]["value"] == CLIP and sound["autoplay"]["value"], "剪辑或自动播放未保存")
    require(not (root / (CLIP + ".meta")).exists(), "生成了未请求的元数据")
    report = verify(binaries, root, package)
    require((package / CLIP).read_bytes() == clip.read_bytes(), "交付剪辑与原文不一致")
    require(before == (snapshot(source), snapshot(audio)), "原始工程发生变化")
    write(out / "results.json", report)
    print("无插件工程新增声源、体检与回放通过", report, flush=True)


if __name__ == "__main__":
    main()
