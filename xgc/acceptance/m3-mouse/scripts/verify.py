"""在独立 LanternHarbor 副本上验证 Win32 鼠标、工具栏、撤销和保存。"""
import argparse
import ctypes as C
import hashlib
import json
import math
import os
import shutil
import subprocess
import time
from ctypes import wintypes as W
from pathlib import Path

from PIL import ImageGrab

XGC = Path(__file__).resolve().parents[3]
SOURCE = XGC / "acceptance/real-project/LanternHarbor-xgc"
SCENE = Path("scenes/harbor.json")
WIDTHS = (1280, 1440, 1920)
MODE = {
    "move": (153, "position", [-3.0, 0.55, 3.3]),
    "rotate": (223, "rotation", [math.sqrt(0.5), 0, 0, math.sqrt(0.5)]),
    "scale": (300, "scale", [0.27, 1.1, 0.18]),
}
U = C.WinDLL("user32", use_last_error=True)
U.SetProcessDPIAware()
U.WindowFromPoint.argtypes = [W.POINT]
U.WindowFromPoint.restype = W.HWND
U.GetForegroundWindow.restype = W.HWND
U.GetAncestor.restype = W.HWND
U.GetAncestor.argtypes = [W.HWND, W.UINT]
U.SetWindowPos.argtypes = [W.HWND, W.HWND, C.c_int, C.c_int, C.c_int, C.c_int, W.UINT]


def require(ok, reason):
    if not ok:
        raise RuntimeError(reason)


def object_row(index):
    """100% 缩放，Scene 行下方首个对象中心为 188，默认行距 24，行号从 1 开始。"""
    return 188 + (index - 1) * 24


def viewport_edges(shot):
    # 窗口改尺寸时会保留用户面板宽度，以港口顶部没有物体的天空横线测量视口。
    sky = shot.getpixel((shot.width // 2, 117))
    require(min(sky) > 120, "港口视口顶部被遮挡")
    xs = [x for x in range(shot.width)
          if all(abs(a - b) <= 4 for a, b in zip(shot.getpixel((x, 117)), sky))]
    require(len(xs) >= shot.width * 0.45 and xs[-1] - xs[0] + 1 == len(xs), "无法定位视口边界")
    return xs[0], xs[-1] + 1


def rotation_arc(shot, viewport_center):
    """从港口红环的左半边取四分之一周，避免用旧视口的固定投影。"""
    # 任意倾斜椭圆都可以用 y = cy + ry * sin(t) 参数化。
    # 在左半边从 -45° 到 45°。中间被其他轴遮挡时在相邻行取样。
    cx = viewport_center + 180
    rows = {}
    for y in range(285, 410):
        xs = [x for x in range(cx - 25, cx + 26) if shot.getpixel((x, y)) == (245, 89, 90)]
        if xs:
            rows[y] = xs
    require(len(rows) >= 50, "红色旋转环不完整")
    cy = (max(rows) + min(rows)) / 2
    ry = (max(rows) - min(rows)) / 2
    require(38 <= ry <= 48, f"红色旋转环高度异常 {2 * ry}")
    points = []
    for step in range(9):
        target = cy + ry * math.sin(math.radians(-45 + 90 * step / 8))
        # 只采靠左的红线，避免另一侧或交叉轴被当作拖动起点。
        nearby = [y for y, xs in rows.items() if abs(y - target) <= 4 and min(xs) < cx - 3]
        require(nearby, f"未找到红环左侧 {target:.1f}")
        y = min(nearby, key=lambda row: abs(row - target))
        points.append((min(rows[y]), y))
    return points


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def write(path, value):
    path.write_text(json.dumps(value, ensure_ascii=False, indent=2) + "\n", encoding="utf8", newline="\n")


def idle_ms():
    info = (W.DWORD * 2)(8, 0)
    require(U.GetLastInputInfo(C.byref(info)), "无法确认输入设备空闲")
    return (C.windll.kernel32.GetTickCount() - info[1]) % (2**32)


def editor_window(proc, caption="XGC Editor"):
    deadline = time.monotonic() + 40
    result = []

    @C.WINFUNCTYPE(W.BOOL, W.HWND, W.LPARAM)
    def visit(hwnd, _):
        pid = W.DWORD()
        U.GetWindowThreadProcessId(hwnd, C.byref(pid))
        if pid.value == proc.pid and U.IsWindowVisible(hwnd):
            title = C.create_unicode_buffer(256)
            U.GetWindowTextW(hwnd, title, len(title))
            if caption in title.value:
                result.append(hwnd)
        return True

    while not result and proc.poll() is None and time.monotonic() < deadline:
        U.EnumWindows(visit, 0)
        time.sleep(0.2)
    require(result, f"未找到本次启动的 {caption}，退出码 {proc.poll()}")
    return result[0]


class Window:
    def __init__(self, proc, left, width, out):
        self.proc, self.out = proc, out
        self.hwnd = editor_window(proc)
        self.left, self.top, self.width, self.height = left, 120, width, 720
        outer, pt, inner = W.RECT(), W.POINT(), W.RECT()
        U.ShowWindow(self.hwnd, 9)
        U.GetWindowRect(self.hwnd, C.byref(outer))
        U.ClientToScreen(self.hwnd, C.byref(pt))
        U.GetClientRect(self.hwnd, C.byref(inner))
        # 仅测试进程置顶。实测客户区，避免把系统标题栏计入 1280 / 1440 / 1920。
        require(U.SetWindowPos(self.hwnd, -1, left + outer.left - pt.x, self.top + outer.top - pt.y,
                               width + outer.right - outer.left - inner.right,
                               self.height + outer.bottom - outer.top - inner.bottom, 0x40),
                f"无法设置编辑器窗口 {C.get_last_error()}")
        U.SetForegroundWindow(self.hwnd)
        time.sleep(2)
        self.guard(20, 20, active=False)
        if U.GetForegroundWindow() != self.hwnd:
            self.click(45, 20, active=False)

    def guard(self, x, y, active=True):
        pt, rect = W.POINT(), W.RECT()
        require(self.proc.poll() is None and U.GetClientRect(self.hwnd, C.byref(rect))
                and U.ClientToScreen(self.hwnd, C.byref(pt))
                and (pt.x, pt.y, rect.right, rect.bottom) == (self.left, self.top, self.width, self.height),
                f"客户区不符 {(pt.x, pt.y, rect.right, rect.bottom)}")
        px, py = pt.x + x, pt.y + y
        require(0 <= x < self.width and 0 <= y < self.height
                and U.GetAncestor(U.WindowFromPoint(W.POINT(px, py)), 2) == self.hwnd,
                f"编辑器被遮挡或坐标越界 {(px, py)}")
        require(not active or U.GetForegroundWindow() == self.hwnd, "编辑器失去焦点")
        return px, py

    def point(self, x, y, active=True):
        px, py = self.guard(x, y, active)
        require(U.SetCursorPos(px, py), "不能移动鼠标")
        time.sleep(0.095)
        cursor = W.POINT()
        require(U.GetCursorPos(C.byref(cursor)) and (cursor.x, cursor.y) == (px, py), "鼠标被移动")
        self.guard(x, y, active)

    def click(self, x, y, distance=0, active=True, arc=()):
        self.point(x, y, active)
        try:
            U.mouse_event(2, 0, 0, 0, 0)
            time.sleep(0.12)
            for px, py in arc:
                self.point(px, py)
            if distance:
                # 第一次移动超过 egui 的拖动判据，再分帧移动到目标。
                for i in range(8):
                    self.point(x - 9 - round((distance - 9) * i / 7), y)
        finally:
            U.mouse_event(4, 0, 0, 0, 0)
        time.sleep(0.45)

    def capture(self, name):
        for x in (1, self.width // 2, self.width - 2):
            for y in (1, self.height // 2, self.height - 2):
                self.guard(x, y)
        image = ImageGrab.grab((self.left, self.top, self.left + self.width, self.top + self.height),
                               all_screens=True)
        self.guard(20, 20)
        require(image.size == (self.width, self.height), image.size)
        image.save(self.out / (name + ".png"))
        return image

    def save(self, name):
        scene = self.out / "project" / SCENE
        previous = scene.stat().st_mtime_ns
        self.click(40, 55)
        # 等待原子替换完成。Windows 在替换期间可能短暂拒绝读，反复打开也会干扰替换。
        deadline = time.monotonic() + 20
        while True:
            try:
                if scene.stat().st_mtime_ns != previous:
                    break
            except (FileNotFoundError, PermissionError):
                pass
            self.guard(40, 55)
            require(time.monotonic() < deadline, f"{name} 未观察到场景更新")
            time.sleep(0.1)
        time.sleep(0.45)
        file = self.out / (name + ".json")
        shutil.copyfile(scene, file)
        return json.loads(file.read_bytes())


def validate(before, after, mode):
    _, field, expected = MODE[mode]
    baseline = json.loads(json.dumps(before))
    values = []
    for doc in [baseline, after]:
        payload = doc["payload"]
        entity, = [e for e in payload["entities"] if e["id"] == "5"]
        parts = {c["component"]: dict(c["fields"]) for c in entity["components"]}
        require(parts[259]["value"]["value"] == "DockPostB", "选中对象不符")
        require(parts[257] == parts[261], "根节点的局部与世界变换不一致")
        values.append(parts[257][field]["value"])
        for key in [257, 261]:
            parts[key][field]["value"] = None
        entity.pop("revision")
        payload.pop("revision")
    require(baseline == after, "存盘时存在预期外的字段或实体变化")
    require(values[0] != values[1] and len(values[1]) == len(expected)
            and all(abs(x - y) < 1e-5 for x, y in zip(values[1], expected)), f"{field} {values}")
    return dict(field=field, before=values[0], after=values[1])


def save_baseline(bin_dir, project):
    """用当前 CLI 在单独的原生副本上做一次无编辑保存，避免把旧序列化布局当作契约。"""
    shutil.copytree(SOURCE, project, ignore=shutil.ignore_patterns(".xgc-project.lock"))
    scene = project / SCENE
    requests = [
        {"jsonrpc": "2.0", "id": i, "method": method, "params": {"path": str(scene)}}
        for i, method in enumerate(("world.load", "world.save"), 1)
    ]
    response = subprocess.run(
        [bin_dir / "xgc.exe", "serve", "--project", project / "project.xgc"],
        input="".join(json.dumps(req) + "\n" for req in requests),
        check=True, encoding="utf8", capture_output=True, timeout=60,
    )
    replies = [json.loads(line) for line in response.stdout.splitlines()]
    require(len(replies) == len(requests), "缺少基准读写回包")
    for req, reply in zip(requests, replies):
        require(reply.get("id") == req["id"] and "result" in reply and "error" not in reply,
                f"基准读写失败 {reply}")
        result = reply["result"]
        require(result["entities"] == 21 and result["revision"] == 0, "港口原生基准不符")
    return sha(scene)


def trial(bin_dir, case, width, mode, left, baseline):
    require(idle_ms() >= 3000, "当前有人操作桌面，停止鼠标试验")
    case.mkdir()
    project = case / "project"
    shutil.copytree(SOURCE, project, ignore=shutil.ignore_patterns(".xgc-project.lock"))
    cursor = W.POINT()
    require(U.GetCursorPos(C.byref(cursor)), "无法记录当前鼠标位置")
    # 每个手势都从空的个人目录启动，防止上轮的布局和吸附选项改变命中目标。
    env = dict(os.environ, APPDATA=str(case), LOCALAPPDATA=str(case))
    with (case / "editor.log").open("wb") as log:
        proc = subprocess.Popen([bin_dir / "xgc-editor.exe", project], stdout=log, stderr=log,
                                env=env, creationflags=subprocess.CREATE_NO_WINDOW)
        try:
            window = Window(proc, left, width, case)
            window.click(52, object_row(5))
            before = window.save("baseline")
            require(sha(case / "baseline.json") == baseline, "编辑器与 CLI 的无编辑保存结果不同")
            left_edge, right_edge = viewport_edges(window.capture("baseline"))
            button = MODE[mode][0] if right_edge - left_edge >= 635 else {
                "move": 137, "rotate": 168, "scale": 199
            }[mode]
            window.click(left_edge + button, 93)
            shot = window.capture("selected")
            # 客户区高 720，港口 X 轴朝左，一世界单位约 42 px。复核投影点确有红色手柄。
            x, y, distance = (left_edge + right_edge) // 2 + 138, 346, 42
            arc = []
            if mode == "scale":
                distance = 40
            elif mode == "rotate":
                arc = rotation_arc(shot, (left_edge + right_edge) // 2)
                x, y = arc.pop(0)
                distance = 0
            require(sum(shot.getpixel((i, j)) == (245, 89, 90)
                        for i in range(x - 6, x + 7) for j in range(y - 6, y + 7)) >= 4,
                    f"未找到红色 X 手柄 {(x,y)}")
            window.click(x, y, distance, arc=arc)
            window.capture("dragged")
            saved = window.save("saved")
            window.capture("saved")
            change = validate(before, saved, mode)
            window.click(105, 55)
            undone = window.save("undo")
            require(undone == before and sha(case / "undo.json") == baseline,
                    "一次 Undo 未逐字节恢复拖动前场景")
            window.click(175, 55)
            window.save("redo")
            require(sha(case / "redo.json") == sha(case / "saved.json"), "Redo 未逐字节恢复场景")
        finally:
            if proc.poll() is None:
                if "window" in locals() and U.GetForegroundWindow() == window.hwnd:
                    if idle_ms() >= 300:
                        U.SetCursorPos(cursor.x, cursor.y)
                    U.PostMessageW(window.hwnd, 0x10, 0, 0)
                    try:
                        proc.wait(4)
                    except subprocess.TimeoutExpired:
                        pass
                if proc.poll() is None:
                    proc.terminate()
                    proc.wait(8)
    check = subprocess.run([bin_dir / "xgc.exe", "check", project], check=True,
                           capture_output=True, encoding="utf8")
    require("problems=0" in check.stdout and "check: OK" in check.stdout, check.stdout)
    require(sha(project / SCENE) == sha(case / "saved.json"), "关闭后文件变化")
    return dict(width=width, height=720, mode=mode, grip=[x, y], dx=-distance, arc=arc, **change,
                undo=True, redo=True, check=check.stdout.strip().splitlines(),
                hashes={p: sha(case / p) for p in ["baseline.json", "saved.json", "saved.png"]})


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    parser.add_argument("--bin", type=Path, default=XGC / "target/debug")
    parser.add_argument("--left", type=int, default=0, help="客户区左边缘的屏幕横坐标")
    parser.add_argument("--width", type=int, choices=WIDTHS)
    parser.add_argument("--mode", choices=MODE)
    args = parser.parse_args()
    out = args.out.resolve()
    require(not out.is_relative_to(SOURCE.resolve()), "输出目录不得位于源项目内")
    out.mkdir(parents=True)
    bindir = args.bin.resolve()
    report = dict(input="desktop-mouse", editor=sha(bindir / "xgc-editor.exe"), cli=sha(bindir / "xgc.exe"),
                  source=sha(SOURCE / SCENE), runs=[])
    report["baseline"] = save_baseline(bindir, out / "reference")
    for width in [args.width] if args.width else WIDTHS:
        for mode in [args.mode] if args.mode else MODE:
            time.sleep(3.2)
            result = trial(bindir, out / f"{width}-{mode}", width, mode, args.left, report["baseline"])
            report["runs"].append(result)
            write(out / "results.json", report)
            print(width, mode, result["after"], flush=True)
    require(report["source"] == sha(SOURCE / SCENE), "源场景已变更")


if __name__ == "__main__":
    main()
