"""实窗选中 XGame 柱体，按预制体还原位置、模型、动画状态速度或事件时间，复查保存文件与撤销。"""
import argparse
from copy import deepcopy
import json
from pathlib import Path
import shutil
import time

from PIL import ImageGrab

from verify import U, XGC, require
from verify_close import test_window
from verify_projects import snapshot


SCENE = Path("scenes/showcase.json")


def positions(path):
    rows = json.loads(path.read_text(encoding="utf8"))["payload"]["entities"]
    return {(int(row["id"]), c["component"]): dict(c["fields"])["position"]["value"]
            for row in rows if int(row["id"]) in (22, 23, 24)
            for c in row["components"] if c["component"] in (257, 261)}


def models(path):
    rows = json.loads(path.read_text(encoding="utf8"))["payload"]["entities"]
    return {int(row["id"]): dict(c["fields"])["model"]["value"]
            for row in rows if int(row["id"]) in (22, 23, 24)
            for c in row["components"] if c["component"] == 513}


def change_source(project):
    path = project / "Prefabs/Pillar.prefab.json"
    doc = json.loads(path.read_text(encoding="utf8"))
    for row in doc["payload"]["world"]["entities"]:
        n = int(row["id"])
        if n not in (37, 38):
            continue
        mesh = next(c for c in row["components"] if c["component"] == 513)
        dict(mesh["fields"])["model"]["value"] = "builtin://sphere" if n == 37 else "builtin://cube"
    path.write_text(json.dumps(doc, ensure_ascii=False), encoding="utf8")


def graphs(path):
    rows = json.loads(path.read_text(encoding="utf8"))["payload"]["entities"]
    return {int(r["id"]): c for r in rows if int(r["id"]) in (22, 23, 24)
            for c in r["components"] if c["component"] == 1285}


def states(graph):
    return dict(graph["fields"])["machine"]["value"]["states"]["value"]


def set_idle(graph, speed):
    idle = next(s["value"] for s in states(graph) if s["value"]["name"]["value"] == "Idle")
    idle["speed"]["value"] = speed


def prepare_graphs(project):
    scene = project / SCENE
    prefab = project / "Prefabs/Pillar.prefab.json"
    doc = json.loads(scene.read_text(encoding="utf8"))
    sources = json.loads(prefab.read_text(encoding="utf8"))
    rows = doc["payload"]["entities"]
    fox = next(c for r in rows if int(r["id"]) == 25 for c in r["components"] if c["component"] == 1285)
    for i in range(3):
        # 三者的 Idle 都是 9，资产各有不同速度，每次查找都需要换算两侧下标。
        for entities, first, offset, speed in [
            (rows, 22, i, 9.0), (sources["payload"]["world"]["entities"], 36, i + 1, 2.0 + i)
        ]:
            target = next(r for r in entities if int(r["id"]) == first + i)
            graph = deepcopy(fox)
            items = states(graph)
            items[:] = items[offset:] + items[:offset]
            set_idle(graph, speed)
            target["components"].append(graph)
    scene.write_text(json.dumps(doc, ensure_ascii=False), encoding="utf8")
    prefab.write_text(json.dumps(sources, ensure_ascii=False), encoding="utf8")


def event_table(path, member=23):
    rows = json.loads(path.read_text(encoding="utf8"))["payload"]["entities"]
    table = next(c for row in rows if int(row["id"]) == member
                 for c in row["components"] if c["component"] == 1281)
    return [(e["value"]["name"]["value"], e["value"]["time"]["value"])
            for e in dict(table["fields"])["events"]["value"]]


def group_events(scene):
    return {n: event_table(scene, n) for n in (22, 23, 24)}


def prepare_events(project, group=False):
    tables = [
        (project / SCENE, 23, [("Land", 0.125), ("Jump", 0.25)]),
        (project / "Prefabs/Pillar.prefab.json", 37, [("Jump", 0.25), ("Land", 0.75)]),
    ]
    if group:
        # 邻居与中间成员的事件顺序相反，来源也各自反序，按下标读或共用第一行都会出错。
        for offset in (-1, 1):
            tables.append((project / SCENE, 23 + offset,
                           [("Jump", 0.25), ("Land", 0.375 + offset * 0.125)]))
            tables.append((project / "Prefabs/Pillar.prefab.json", 37 + offset,
                           [("Land", 0.75 + offset * 0.125), ("Jump", 0.25)]))
    for path, member, entries in tables:
        doc = json.loads(path.read_text(encoding="utf8"))
        data = doc["payload"]
        row = next(r for r in data.get("world", data)["entities"] if int(r["id"]) == member)
        require(all(c["component"] != 1281 for c in row["components"]), "柱体已有 Animator")
        items = [{"kind": "struct", "value": {"name": {"kind": "string", "value": name},
                                              "time": {"kind": "f64", "value": t}}}
                 for name, t in entries]
        row["components"].append({"component": 1281,
                                  "fields": [["events", {"kind": "list", "value": items}]]})
        path.write_text(json.dumps(doc, ensure_ascii=False), encoding="utf8")


def check_events(editor, out, project):
    prepare_events(project)
    scene = project / SCENE
    original = snapshot(project)
    initial = event_table(scene)
    with test_window(editor, out, project) as (proc, hwnd, guard, post, click):
        def capture(name):
            guard()
            time.sleep(0.45)
            picture = ImageGrab.grab(window=hwnd).convert("RGB")
            require(picture.size == (1280, 720), "实窗客户区大小有变化")
            picture.save(out / f"{name}.png")

        guard()
        require(U.PostMessageW(hwnd, 0x86, 1, 0) and U.PostMessageW(hwnd, 7, 0, 0),
                "测试窗口未收到焦点消息")
        time.sleep(0.25)
        click(80, 453)
        filter_field(hwnd, guard, click, "EVENTS", 166)
        capture("filtered")
        click(966, 301)
        capture("review")
        require(snapshot(project) == original, "查看事件时改写了工程")
        click(987, 498)
        capture("reverted")
        require(snapshot(project) == original, "还原直接改写了磁盘")
        click(39, 54)
        capture("saved")
        saved = scene.read_bytes()
        after = event_table(scene)
        print("before", initial, "after", after, flush=True)
        require(after == [("Land", 0.75), ("Jump", 0.25)], "按序号误读了另一条事件")
        click(102, 54)
        click(39, 54)
        capture("undo")
        require(event_table(scene) == initial, "撤销后事件表未恢复")
        click(181, 54)
        click(39, 54)
        capture("redo")
        require(scene.read_bytes() == saved, "重做结果与首次保存不同")
        post(0x10)
        require(proc.wait(timeout=12) == 0, "退出失败")
    check_written(project, original)
    print("event #23, review, revert, save, undo, redo OK", flush=True)


def filter_field(hwnd, guard, click, query, y=238):
    click(1025, y)
    for key in map(ord, query):
        guard()
        scan = (U.MapVirtualKeyW(key, 0) << 16) | 1
        require(U.PostMessageW(hwnd, 0x100, key, scan), "属性搜索按下失败")
        time.sleep(0.07)
        guard()
        require(U.PostMessageW(hwnd, 0x101, key, scan | 0xC0000000), "属性搜索松开失败")
        time.sleep(0.12)


def check(editor, out, project, by_model, by_graph, by_events):
    detail = by_graph or by_events
    if by_events:
        prepare_events(project, group=True)
        initial = group_events(project / SCENE)
    elif by_graph:
        prepare_graphs(project)
        initial = graphs(project / SCENE)
    if by_model:
        change_source(project)
    original = snapshot(project)
    scene = project / SCENE
    refs = models(scene)
    start = positions(scene)
    require(len(start) == 6 and start[22, 257] == [-9, 0.5, 0], "XGame 柱体基线不符")
    # 展示场景原件的派生变换滞后。打开后按单位旋转、单位父缩放逐层求解，撤销须恢复打开时的值。
    for n in [23, 24]:
        start[n, 261] = [a + b for a, b in zip(start[n - 1, 261], start[n, 257])]
    with test_window(editor, out, project) as (proc, hwnd, guard, post, click):
        def capture(name):
            guard()
            time.sleep(0.45)
            picture = ImageGrab.grab(window=hwnd).convert("RGB")
            require(picture.size == (1280, 720), "实窗客户区大小有变化")
            picture.save(out / f"{name}.png")
            return picture

        def mouse(x, y, edge=None):
            guard()
            xy = x + (y << 16)
            ok = U.PostMessageW(hwnd, 0x200, int(edge != 0x201), xy)
            if edge is not None:
                ok = ok and U.PostMessageW(hwnd, edge, int(edge == 0x201), xy)
            require(ok, "框选事件投递失败")
            time.sleep(0.18)

        guard()
        require(U.PostMessageW(hwnd, 0x86, 1, 0) and U.PostMessageW(hwnd, 7, 0, 0),
                "测试窗口未收到焦点消息")
        capture("before")
        # 不移动系统鼠标。后台窗口会在移动后收到移出事件，最后一步与松手一起投递。
        mouse(379, 199, 0x201)
        for i in range(1, 7):
            mouse(379 + 99 * i // 8, 199 + 214 * i // 8)
        mouse(478, 413, 0x202)
        selected = capture("selection")
        for y in [429, 453, 477]:
            # GPU 抖动会使纯色背景偏移一个色阶。
            pixel = selected.getpixel((159, y))
            require(max(abs(a - b) for a, b in zip(pixel, (25, 93, 161))) <= 1,
                    f"未选中第 {y} 行")
        if by_model or detail:
            query = "EVENTS LAND" if by_events else "IDLE SPEED" if by_graph else "MODEL"
            filter_field(hwnd, guard, click, query)
            capture("filtered")
        click(1010, 316 if detail else 292)
        if by_model or detail:
            capture("actions")
        click(985, 350 if detail else 325)
        capture("review")
        require(snapshot(project) == original, "查看来源时工程被改写")
        if by_model:
            # #22 无需修改。预览后临时移走它的来源模型，另两个成员也必须保持原值。
            box = project / "Resources/Box.glb"
            backup = out / "Box.glb"
            require(not backup.exists(), "备用路径已占用")
            box.rename(backup)
            try:
                click(970, 538)
                capture("blocked")
                # 失败后不点保存，先核对原件。成功后一次撤销须恢复最初三项，排除隐藏的部分写入。
                require(models(scene) == refs, "来源失效时写入了部分成员")
            finally:
                backup.rename(box)
            require(snapshot(project) == original, "拒绝操作时工程已变化")
            click(1038, 318)
            capture("refreshed")
        click(970, 570 if detail else 538 if by_model else 562)
        capture("restored")
        require(snapshot(project) == original, "还原直接改写了磁盘")
        click(39, 54)
        capture("saved")
        if by_events:
            restored = group_events(scene)
            require(restored == {22: [("Jump", 0.25), ("Land", 0.625)],
                                 23: [("Land", 0.75), ("Jump", 0.25)],
                                 24: [("Jump", 0.25), ("Land", 0.875)]},
                    f"事件来源错位或误写邻项 {restored}")
            require(positions(scene) == start and models(scene) == refs, "还原事件时改变了位置或模型")
        elif by_graph:
            expected = deepcopy(initial)
            restored = {22: 2.0, 23: 3.0, 24: 4.0}
            for n, speed in restored.items():
                set_idle(expected[n], speed)
            require(graphs(scene) == expected, "Idle 未按名称还原，或误写了同级字段")
            require(positions(scene) == start and models(scene) == refs, "还原状态时改变了位置或模型")
        elif by_model:
            restored = models(scene)
            require(restored == {22: refs[22], 23: "builtin://sphere", 24: "builtin://cube"},
                    f"模型来源错位 {restored}")
            require(positions(scene) == start, "还原模型时改变了位置")
        else:
            restored = positions(scene)
            require(restored[22, 257] == restored[22, 261] == [0, 0, 0], "实例根位置未恢复")
            for n in [23, 24]:
                require(restored[n, 257] == start[n, 257], f"#{n} 局部位置被误改")
                expected = [a + b for a, b in zip(restored[n - 1, 261], start[n, 257])]
                require(all(abs(a - b) < 1e-5 for a, b in zip(restored[n, 261], expected)),
                        f"#{n} 世界位置未传播")
        saved = scene.read_bytes()
        print("restored", restored, flush=True)
        click(102, 54)
        click(39, 54)
        capture("undo")
        require(positions(scene) == start and models(scene) == refs, "一次撤销未恢复整棵实例")
        if by_events:
            require(group_events(scene) == initial, "撤销未恢复三个成员各自的事件表")
        elif by_graph:
            require(graphs(scene) == initial, "未恢复三个实例各自的状态顺序或速度")
        click(181, 54)
        click(39, 54)
        capture("redo")
        require(scene.read_bytes() == saved, "重做后的场景与首次还原保存不一致")
        post(0x10)
        require(proc.wait(timeout=12) == 0, "退出失败")
    check_written(project, original)
    print("selection #22-24, review, revert, save, undo, redo OK", flush=True)


def check_written(project, original):
    after = snapshot(project)
    require(set(original) == set(after) and
            [f for f in original if original[f] != after[f]] == [SCENE], "意外改写场景以外文件")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--project", type=Path, default=XGC.parent / "projects/XGame")
    parser.add_argument("--bin", type=Path, default=XGC / "target/debug")
    parser.add_argument("--out", type=Path, required=True)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--events", action="store_true", help="验证按事件名还原时间")
    mode.add_argument("--event-group", action="store_true", help="框选三个成员逐一还原同名事件")
    mode.add_argument("--graph", action="store_true", help="用副本验证按状态名还原动画速度")
    mode.add_argument("--models", action="store_true", help="用副本验证各成员独立还原模型")
    args = parser.parse_args()
    source, out = args.project.resolve(), args.out.resolve()
    require(not out.is_relative_to(source), "输出目录不能在源工程内")
    original = snapshot(source)
    out.mkdir(parents=True)
    project = out / "XGame"
    shutil.copytree(source, project, ignore=shutil.ignore_patterns(".xgc-project.lock"))
    (project / ".xgc-project.lock").touch(exist_ok=False)
    try:
        editor = args.bin.resolve() / "xgc-editor.exe"
        if args.events:
            check_events(editor, out, project)
        else:
            check(editor, out, project, args.models, args.graph, args.event_group)
    finally:
        require(snapshot(source) == original, "源工程已变化")
        print("original unchanged", len(original))


if __name__ == "__main__":
    main()
