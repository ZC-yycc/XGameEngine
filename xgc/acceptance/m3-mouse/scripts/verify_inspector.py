"""实窗锁定平台中层、选择顶层，从 Inspector 执行方法、添加组件和移去父级。"""
import argparse
import time
from pathlib import Path

from PIL import ImageGrab

from verify import XGC, object_row, require, sha
from verify_close import SOURCE, test_window, type_search
from verify_parenting import read_scene
from verify_removal import branch_copy


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--bin", type=Path, default=XGC / "target/debug")
    args = parser.parse_args()
    out = args.out.resolve()
    require(not out.is_relative_to(SOURCE.parent.parent), "输出目录不能位于原工程内")
    out.mkdir(parents=True, exist_ok=False)
    print(out, flush=True)
    editor = args.bin.resolve() / "xgc-editor.exe"
    scene, digest = branch_copy(out)

    def wait_saved(predicate, reason):
        # 大工程并发编译时原子替换可能比一次点击间隔慢。始终核对正式文件。
        deadline = time.monotonic() + 8
        while not predicate(sha(scene)):
            require(time.monotonic() < deadline, reason)
            time.sleep(0.08)

    def verify_root():
        actual = read_scene(scene)
        require(260 not in actual[14], "锁定对象 #14 仍有父级")
        require(actual[15][260]["entity"] == 14, "层级选择 #15 的父级被误删")
        require(actual[14][257]["position"] == before[14][261]["position"], "顶层局部位置不符")
        for entity in (14, 15):
            require(actual[entity][261] == before[entity][261], f"#{entity} 世界姿态变化")

    with test_window(editor, out, scene.name) as window:
        proc, hwnd, guard, post, click = window

        def capture(name):
            guard()
            ImageGrab.grab(window=hwnd).save(out / f"{name}.png")

        click(34, 55)
        original = sha(scene)
        before = read_scene(scene)
        click(86, object_row(3))
        capture("selected")
        click(1082, 94)
        click(86, object_row(4))
        capture("locked")

        # 先运行注册的局部重置方法。顶层只应更新世界姿态，不改局部值和父编号。
        click(1018, 192)
        type_search(hwnd, guard, "reset")
        capture("method")
        click(949, 301)
        require(sha(scene) == original, "调用方法不能提前保存")
        click(34, 55)
        wait_saved(lambda digest: digest != original, "重置局部变换未保存")
        reset = read_scene(scene)
        require(reset[14][257] == {"position": [0, 0, 0], "rotation": [0, 0, 0, 1], "scale": [1, 1, 1]},
                "重置没有命中锁定对象")
        require(reset[15][257] == before[15][257] and reset[15][260] == before[15][260],
                "误改了层级选择的局部变换或父级")
        require(reset[14][261] == before[13][261] and reset[15][261] != before[15][261],
                "没有按父子关系刷新世界变换")
        capture("reset")
        click(104, 55)
        click(34, 55)
        wait_saved(lambda digest: digest == original, "撤销方法后子树未恢复")

        # 锁定时组件入口在第二行。保存文件只允许比原件多出一个默认速度组件。
        click(1043, 160)
        type_search(hwnd, guard, "velocity", confirm=True)
        capture("added")
        require(sha(scene) == original, "添加组件不能提前保存")
        click(34, 55)
        wait_saved(lambda digest: digest != original, "添加组件未保存")
        added = read_scene(scene)
        require(added[14].pop(258, None) == {"linear": [0, 0, 0]} and added == before,
                "组件默认值、添加目标或其余场景数据错误")
        click(104, 55)
        click(34, 55)
        wait_saved(lambda digest: digest == original, "撤销添加组件未恢复原文件")

        # 用组件搜索定位父级，避免变换方法和名称栏改变行高后点错字段。
        click(1018, 192)
        type_search(hwnd, guard, "parent")
        capture("parent")
        click(1252, 222)
        require(sha(scene) == original, "移除父级不能提前保存")
        click(34, 55)
        wait_saved(lambda digest: digest != original, "移除父级未保存")
        capture("saved")
        verify_root()
        saved = sha(scene)
        click(104, 55)
        click(34, 55)
        wait_saved(lambda digest: digest == original, "一次撤销未还原")
        click(175, 55)
        click(34, 55)
        wait_saved(lambda digest: digest == saved, "一次重做未还原")
        post(0x10)
        require(proc.wait(timeout=10) == 0, "关闭失败")

    with test_window(editor, out, scene.name) as window:
        proc, hwnd, guard, post, click = window
        click(86, object_row(3))
        click(34, 55)
        guard()
        ImageGrab.grab(window=hwnd).save(out / "reopened.png")
        verify_root()
        post(0x10)
        require(proc.wait(timeout=10) == 0, "重开后关闭失败")
    require(sha(SOURCE) == digest, "原件已变化")
    print("Locked Inspector Win32 OK", flush=True)


if __name__ == "__main__":
    main()
