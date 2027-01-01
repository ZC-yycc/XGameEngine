"""读取本次收集关回放产物，仅在内存中检验反例，保留原始文件。"""
import argparse
from pathlib import Path

from verify_collect import check_frame, check_slot, check_trace


def rejects(check, data, count, reason):
    try:
        check(data, count)
    except ValueError:
        return
    raise AssertionError(f"漏报{reason}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path, help="本次 verify_collect.py 的输出目录")
    root = parser.parse_args().out / "source"
    full = root / "full"
    trace = (full / "trace.txt").read_bytes()
    start = (full / "frame-1.png").read_bytes()
    win = (full / "frame-215.png").read_bytes()
    slot, = (root / "new").rglob("collect.sav")
    won = slot.read_bytes()
    reset, = (root / "resume").rglob("collect.sav")
    check_trace(trace, 235)
    check_frame(start, 0)
    check_frame(win, 3)
    check_slot(won, 3)
    check_slot(reset.read_bytes(), 0)
    rejects(check_trace, b"\n" * 236, 235, "空白轨迹")
    rejects(check_trace, trace.replace(b"\n2\t", b"\n1\t", 1), 235, "重复步号")
    rejects(check_trace, trace.replace(b"Main.json", b"Next.json", 1), 235, "错误场景")
    rejects(check_frame, start[:8], 0, "只有签名的 PNG")
    rejects(check_frame, win, 0, "用通关画面代替初始画面")
    rejects(check_frame, start, 3, "星星未点亮")
    rejects(check_slot, b"", 0, "重玩时清空了整个存档")
    rejects(check_slot, won.replace(b"id: 3,", b"id: 4,", 1), 3, "星星数量正确但实体错误")
    print("收集关反例通过，3 项轨迹、3 项截图、2 项存档")


if __name__ == "__main__":
    main()
