"""UI14 记录真实双窗的位置，断开副屏后校验两次运行来自同一批。"""
import hashlib
import json


def check_windows(main, floating, missing):
    for window in (main, floating):
        left, top, right, bottom = window["bounds"]
        x, y = window["origin"]
        width, height = window["client"]
        if (not window["display"] or window["dpi"] <= 0 or min(width, height) <= 0
                or x < left or y < top or x + width > right or y + height > bottom):
            raise RuntimeError(f"客户区未完整落在显示器内 {window}")
    if (main["display"] == floating["display"]) != missing:
        raise RuntimeError("窗口所在屏幕与预期不符")


def check_restart(saved, current):
    for name in ("main", "floating"):
        if saved[name] != current[name]:
            raise RuntimeError(f"{name} 重启后位置、大小、显示器或 DPI 改变 {saved[name]} -> {current[name]}")


def digest(path):
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def prepared(exe, folder, width, windows):
    main, floating = windows["main"], windows["floating"]
    check_windows(main, floating, False)
    if main["dpi"] == floating["dpi"]:
        raise RuntimeError("断屏准备要求两台显示器的实际 DPI 不同")
    layout = folder / "XGC/Editor/layout.json"
    data = json.loads(layout.read_bytes())
    displays = [w["placement"]["display"] for w in data["windows"]]
    if data["format"] != "xgc-ui/workspace/1" or displays != [main["display"], floating["display"]]:
        raise RuntimeError("保存的显示器与实窗所在屏幕不一致")
    return dict(width=width, windows=windows, executable=digest(exe),
                layout=digest(layout), drag=digest(folder / "drag.log"))


def verify_prepared(exe, folder, width):
    record = json.loads((folder / "prepared.json").read_bytes())
    if record != prepared(exe, folder, width, record["windows"]):
        raise RuntimeError("程序、布局、拖动记录或验收宽度与断屏准备不一致")
    return record["windows"]["main"]["display"]
