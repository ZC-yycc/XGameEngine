"""用 Win32 关闭请求验证编辑器的保存、放弃和取消。只向本次启动的窗口发送消息。"""
import argparse
from contextlib import contextmanager
import ctypes as C
from ctypes import wintypes as W
import json
import os
from pathlib import Path
import subprocess
import time

from verify import U, XGC, editor_window, require, sha, write

SOURCE = XGC.parent / "projects/XGame/scenes/showcase.json"
U.PostMessageW.argtypes = [W.HWND, W.UINT, W.WPARAM, W.LPARAM]
U.GetWindowThreadProcessId.argtypes = [W.HWND, C.POINTER(W.DWORD)]
U.GetDpiForWindow.argtypes = [W.HWND]


@contextmanager
def test_window(editor, folder, *args, caption="XGC Editor"):
    """只控制指定子进程的 1280×720 窗口，将用户配置限制在本次测试目录。"""
    startup = subprocess.STARTUPINFO()
    startup.dwFlags |= subprocess.STARTF_USESHOWWINDOW
    startup.wShowWindow = subprocess.SW_HIDE
    env = dict(os.environ, APPDATA=str(folder), LOCALAPPDATA=str(folder))
    proc = subprocess.Popen([editor, *args], cwd=folder, env=env, startupinfo=startup)
    try:
        hwnd = editor_window(proc, caption)

        def check_window():
            pid = W.DWORD()
            U.GetWindowThreadProcessId(hwnd, C.byref(pid))
            require(proc.poll() is None and pid.value == proc.pid, "测试窗口已关闭或句柄已变")

        def post(msg):
            check_window()
            require(U.PostMessageW(hwnd, msg, 0, 0), f"窗口消息投递失败 {msg:#x}")

        check_window()
        inner, outer = W.RECT(), W.RECT()
        U.GetWindowRect(hwnd, C.byref(outer))
        U.GetClientRect(hwnd, C.byref(inner))
        require(U.GetDpiForWindow(hwnd) == 96, "本组验收要求 100% 缩放")
        # HWND_BOTTOM、SWP_NOMOVE、SWP_NOACTIVATE。无需全局鼠标输入。
        require(U.SetWindowPos(hwnd, 1, 0, 0,
                               1280 + outer.right - outer.left - inner.right,
                               720 + outer.bottom - outer.top - inner.bottom, 0x12),
                "无法调整测试窗口")
        time.sleep(2)

        def click(x, y):
            check_window()
            require(U.GetClientRect(hwnd, C.byref(inner)) and (inner.right, inner.bottom) == (1280, 720),
                    "客户区尺寸不符")
            xy = x + (y << 16)
            # 后台窗口跟踪真实指针时，移动后可能立即收到 WM_MOUSELEAVE。
            # 先核对进程，再紧邻投递一次点击，中间不跨进程查询或等待。
            sent = (U.PostMessageW(hwnd, 0x200, 0, xy),
                    U.PostMessageW(hwnd, 0x201, 1, xy),
                    U.PostMessageW(hwnd, 0x202, 0, xy))
            require(all(sent), f"点击投递失败 ({x}, {y})，移动、按下、松开为 {sent}")
            time.sleep(0.7)

        yield proc, hwnd, check_window, post, click
    finally:
        if proc.poll() is None:
            proc.terminate()
            proc.wait(timeout=8)


def add_component(hwnd, guard, click, query):
    """直接检验搜索与回车。仅向本次编辑器投递按键，不依赖注册顺序和滚动距离。"""
    click(1195, 133)
    type_search(hwnd, guard, query, confirm=True)


def type_search(hwnd, guard, query, *, confirm=False):
    """搜索框已有焦点。只投递英文字母，按调用方需要确认。"""
    require(query.isascii() and query.isalpha(), "搜索词必须为英文字母")
    keys = list(map(ord, query.upper()))
    if confirm:
        keys.append(0x0D)
    for key in keys:
        guard()
        scan = (U.MapVirtualKeyW(key, 0) << 16) | 1
        # 分开按下和松开，避免后台窗口在同次消息处理中丢失文本输入。
        require(U.PostMessageW(hwnd, 0x100, key, scan), f"搜索按下失败 {key}")
        time.sleep(0.07)
        guard()
        require(U.PostMessageW(hwnd, 0x101, key, scan | 0xC0000000), f"搜索松开失败 {key}")
        time.sleep(0.12)
    time.sleep(0.7)


def run_case(editor, folder, save):
    folder.mkdir()
    scene = folder / "scene.json"
    # 只保留展示场景的地面和相机，独立世界无需 DLL、项目清单或外部模型。
    data = json.loads(SOURCE.read_text(encoding="utf8"))
    rows = data["payload"]["entities"]
    rows[:] = [row for row in rows if str(row["id"]) in ("12", "35")]
    require(len(rows) == 2, "展示场景的地面或相机编号已变")
    write(scene, data)
    with test_window(editor, folder, scene.name) as (proc, _, check_window, post, click):
        click(264, 55)  # Entity
        click(42, 55)   # Save
        baseline = scene.read_bytes()
        require(len(json.loads(baseline)["payload"]["entities"]) == 3, "未完成首轮编辑和保存")
        for attempt in range(2):
            click(264, 55)
            post(0x10)  # WM_CLOSE
            time.sleep(0.85)
            check_window()
            require(scene.read_bytes() == baseline, "确认前改写了场景")
            if attempt == 0:
                click(733, 418)  # 取消，再创建一个实体
                check_window()
                require(scene.read_bytes() == baseline, "取消后改写了场景")
        click(816 if save else 455, 418)
        require(proc.wait(timeout=10) == 0, "编辑器未正常退出")
        result = scene.read_bytes()
        count = len(json.loads(result)["payload"]["entities"])
        require(count == 5 if save else result == baseline, "退出后的场景内容不符")
        return dict(saved=save, entities=count, unchanged=result == baseline, exit=proc.returncode)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    parser.add_argument("--bin", type=Path, default=XGC / "target/debug")
    args = parser.parse_args()
    out = args.out.resolve()
    editor = args.bin.resolve() / "xgc-editor.exe"
    out.mkdir(parents=True, exist_ok=False)
    report = dict(editor=sha(editor), source=sha(SOURCE), runs=[])
    for mode in ["save", "discard"]:
        run = run_case(editor, out / mode, mode == "save")
        report["runs"].append(run)
        print(mode, run, flush=True)
    require(report["source"] == sha(SOURCE), "示例场景发生变化")
    write(out / "results.json", report)


if __name__ == "__main__":
    main()
