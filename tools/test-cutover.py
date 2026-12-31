"""主线只构建原生项目。把测试、文档和脚本也纳入检查，避免重新依赖仓库历史。"""

import json
from pathlib import Path
import re
import subprocess
import tempfile
import tomllib
import unittest


ROOT = Path(__file__).resolve().parents[1]
ENGINE = ROOT / "xgc"


def repository_files():
    paths = subprocess.check_output(
        ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard"], cwd=ROOT
    ).decode().split("\0")
    return [name for name in paths if name and (ROOT / name).is_file()]


HOST = "xgc/crates/xgc-host/"


def pending_host(manifests):
    """只从本次检查的内存副本里扣除 UI02 已登记的宿主声明和对应的锁文件边。"""
    host = manifests.get(HOST + "Cargo.toml", {})
    if host.get("package", {}).get("name") != "xgc-host":
        return {}

    sites = {}
    direct = set()
    features = host.get("features", {})
    deps = host.get("dependencies", {})
    windows = host.get("target", {}).get("cfg(windows)", {}).get("dev-dependencies", {})
    if (features.get("editor-window") == ["window-input", "dep:egui"]
            and deps.get("egui") == {"version": "0.30", "default-features": False, "optional": True}):
        del features["editor-window"], deps["egui"]
        direct.add("egui")
        sites.update({
            "src/window.rs": {"editor-window": 5, "egui": 2},
            "src/window/editor.rs": {"egui": 11},
            "src/window/settings/words.rs": {"editor-window": 1, "egui": 3},
            "tests/input.rs": {"editor-window": 2, "egui": 2},
        })
    if (windows.get("egui") == {"version": "0.30", "default-features": False}
            and windows.get("egui-wgpu") == "0.30"):
        del windows["egui"], windows["egui-wgpu"]
        direct.update(("egui", "egui-wgpu"))
        sites.update({
            "tests/static_city_window.rs": {"egui_wgpu": 1},
            "tests/support/display.rs": {"egui": 11, "egui_wgpu": 2, "epaint": 1},
        })

    if direct:
        pending_host_lock(manifests.get("xgc/Cargo.lock", {}), direct)
    return {HOST + name: counts for name, counts in sites.items()}


def pending_host_lock(lock, direct):
    """从宿主逐边核销。同名多份、换源、换版本、其他使用方及孤立旧包仍留给通用拒绝检查。"""
    edges = {
        "xgc-host": direct,
        "egui-wgpu": {"egui", "epaint"},
        "egui": {"emath", "epaint"},
        "epaint": {"ecolor", "emath"},
        "ecolor": {"emath"},
        "emath": set(),
    }
    packages = {}
    for entry in lock.get("package", []):
        name = entry["name"]
        if name in edges:
            packages[name] = None if name in packages else entry
    host = packages.get("xgc-host")
    if not host or "source" in host:
        return
    stack = ["xgc-host"]
    seen = set()
    while stack:
        parent = stack.pop()
        if parent in seen:
            continue
        seen.add(parent)
        deps = packages[parent].get("dependencies", [])
        for name in edges[parent]:
            child = packages.get(name)
            if (child and name in deps and child.get("version") == "0.30.0"
                    and child.get("source") == "registry+https://github.com/rust-lang/crates.io-index"):
                deps.remove(name)
                stack.append(name)
    for name in seen - {"xgc-host"}:
        del packages[name]["name"]


def editor_ui_conflicts(root, files):
    """始终禁止编辑器和启动补丁回流。仅在宿主交接前允许其现存依赖。"""
    current = re.compile(r"(?<![\w-])xgc[-_]ui(?![\w-])")
    old = r"(?:eframe|egui(?:[-_]\w+)*|epaint(?:[-_]\w+)*|emath|ecolor|editor-window)"
    dependency = re.compile(rf"\b{old}\b")
    # 游戏 HUD 的 GPU 标签和 xtask 拒绝名单只是字符串，不能当成导入。
    rust = re.compile(rf'\b{old}\b(?=\s*::)|(?:\buse|\bextern\s+crate|[{{,])\s*{old}\b'
                      r'|\bfeature\s*=\s*"editor-window"')
    introduced = any(name.startswith("xgc/crates/xgc-ui/") for name in files)
    # 先判定是否接入新框架。锁文件可能在清单之前枚举，结果不能依赖枚举顺序。
    manifests = {}
    for name in files:
        path = root / name
        config = path.parent.name == ".cargo" and path.name in {"config", "config.toml"}
        if config or path.name in {"Cargo.toml", "Cargo.lock"}:
            # 解析后再查，覆盖别名、未启用特性、平台依赖、补丁及两个锁文件。
            doc = tomllib.loads(path.read_text(encoding="utf-8-sig"))
            if path.name == "Cargo.toml" and isinstance(doc.get("package"), dict):
                doc["package"] = {"name": doc["package"].get("name")}
            introduced = introduced or bool(current.search(json.dumps(doc, default=str)))
            manifests[name] = doc
    # 登记新框架即停止扣除。完成交接时将 sites 改为空表并删除临时核销函数。
    sites = {} if introduced else pending_host(manifests)
    hits = []
    for name in files:
        path = root / name
        if name.startswith("xgc/vendor/eframe/"):
            hits.append((name, "vendor/eframe"))
            continue
        if name in manifests:
            if match := dependency.search(json.dumps(manifests[name], default=str)):
                hits.append((name, match[0]))
            continue
        if name == "tools/test-cutover.py":
            continue
        if path.suffix not in {".rs", ".py", ".ps1", ".cmd", ".yml", ".yaml", ".sh"}:
            continue
        pattern = rust if path.suffix == ".rs" else dependency
        source = path.read_text(encoding="utf-8-sig")
        if name == "xgc/acceptance/editor.py":
            # 唯一历史例外是固定程序收据中的未测项。不能放过其他引用。
            source = source.replace("egui_gpu_compositor=unmeasured native_surface=unmeasured$", "", 1)
        comment = r"(?m)^\s*//.*" if path.suffix == ".rs" else r"(?m)^\s*#.*"
        remaining = sites.get(name, {}).copy()
        for match in pattern.finditer(re.sub(comment, "", source)):
            token = dependency.search(match[0])[0]
            if remaining.get(token, 0) == 0:
                hits.append((name, token))
                break
            remaining[token] -= 1
    return hits


class ProductTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.files = repository_files()

    def test_single_editor_framework(self):
        hits = editor_ui_conflicts(ROOT, self.files)
        if hits:
            self.fail(f"xgc-ui 接入前必须拆净旧框架，仍有 {len(hits)} 处命中：{hits[:8]}")

    def test_editor_framework_s6_has_no_injected_backend(self):
        # 宿主交接前先锁住 S6，不能再按旧窗口实现改写源码或通过环境变量启动补丁。
        offenders = []
        retired = re.compile(r"\b(?:eframe|egui(?:[-_]\w+)*|epaint|xgc_s6_surface|XGC_S6_WINDOW_MODE|patch_painter|patch_display_app)\b")
        for name in self.files:
            if not name.startswith("xgc/acceptance/s6/") and name not in {
                "xgc/acceptance/window.py", "xgc/acceptance/test_window.py",
            }:
                continue
            path = ROOT / name
            if path.suffix in {".rs", ".py", ".ps1", ".cmd", ".toml"} and retired.search(path.read_text(encoding="utf8")):
                offenders.append(name)
        self.assertEqual(offenders, [], "S6 仍引用旧框架或原生采集补丁")

    def test_editor_framework_host_handoff(self):
        # 宿主交接尚未完成，不能让特性或开发依赖沿另一个清单回到编辑器。
        host = "xgc/crates/xgc-host/Cargo.toml"
        editor = "xgc/crates/xgc-editor/Cargo.toml"
        marker = "xgc/crates/xgc-ui/src/lib.rs"
        archive = "xgc/acceptance/editor.py"
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            for name in (host, editor, marker, archive):
                (root / name).parent.mkdir(parents=True, exist_ok=True)
            dep = '[dev-dependencies]\npainter = { package = "egui-wgpu", version = "0.30" }'
            (root / host).write_text(dep, encoding="utf8")
            (root / editor).write_text(dep, encoding="utf8")
            (root / marker).write_text("", encoding="utf8")
            # 无条件开发依赖也会污染非 Windows 目标。
            self.assertTrue(editor_ui_conflicts(root, [host]))
            self.assertTrue(editor_ui_conflicts(root, [host, marker]))
            self.assertTrue(editor_ui_conflicts(root, [editor]))
            (root / editor).write_text('[dependencies]\nhost = { features = ["editor-window"] }',
                                       encoding="utf8")
            self.assertTrue(editor_ui_conflicts(root, [editor]))
            record = 'r"egui_gpu_compositor=unmeasured native_surface=unmeasured$"'
            (root / archive).write_text(record, encoding="utf8")
            self.assertEqual(editor_ui_conflicts(root, [archive]), [])
            for line in ("import egui", record):
                (root / archive).write_text(record + "\n" + line, encoding="utf8")
                self.assertTrue(editor_ui_conflicts(root, [archive]))

    def test_editor_framework_host_scope(self):
        """宿主待交接时也必须能查出新增消费者、移位的平台依赖和旧包增量。"""
        host = HOST
        manifest = host + "Cargo.toml"
        lock = "xgc/Cargo.lock"
        feature = ('[package]\nname = "xgc-host"\n[features]\n'
                   'editor-window = ["window-input", "dep:egui"]\n[dependencies]\n'
                   'egui = { version = "0.30", default-features = false, optional = true }\n')
        windows = ("[target.'cfg(windows)'.dev-dependencies]\n"
                   'egui = { version = "0.30", default-features = false }\negui-wgpu = "0.30"\n')
        normal = feature + windows
        package = ('[[package]]\nname = "egui"\nversion = "0.30.0"\n'
                   'source = "registry+https://github.com/rust-lang/crates.io-index"\n')
        edge = '[[package]]\nname = "xgc-host"\ndependencies = ["egui"]\n'
        display = host + "tests/support/display.rs"
        source = 'use egui_wgpu::{wgpu, Renderer, ScreenDescriptor};\n'
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)

            def scan(cargo=normal, **more):
                files = {**more, manifest: cargo}
                for name, body in files.items():
                    (root / name).parent.mkdir(parents=True, exist_ok=True)
                    (root / name).write_text(body, encoding="utf8")
                return editor_ui_conflicts(root, list(files))

            self.assertEqual(scan(**{lock: package + edge, display: source}), [])
            for marker, body in (("xgc/crates/xgc-ui/src/lib.rs", ""),
                                 ("xgc/Cargo.toml", '[workspace]\nmembers = ["crates/xgc-ui"]')):
                with self.subTest(marker=marker):
                    files = {lock: package + edge, display: source, marker: body}
                    self.assertEqual({path for path, _ in scan(**files)}, {manifest, lock, display})
                    self.assertEqual(scan("", **{marker: body}), [])
            # 删除其中一组声明时，另一组不得为它的源码提供豁免。
            self.assertTrue(scan(feature, **{display: source}))
            self.assertTrue(scan(windows, **{host + "tests/input.rs": "use egui::Context;"}))
            self.assertTrue(scan(feature, **{lock: package}))
            self.assertTrue(scan(**{lock: package.replace("registry+", "git+") + edge}))
            self.assertTrue(scan(**{lock: package + edge.replace('"egui"', '"egui", "egui"')}))
            self.assertTrue(scan(**{lock: package + edge, "xgc/examples/behaviors-plugin/Cargo.lock": package}))
            for bad in (normal.replace("dev-dependencies", "build-dependencies"),
                        normal.replace("cfg(windows)", "cfg(unix)"),
                        normal.replace("optional = true", "optional = false"),
                        normal + '\n[build-dependencies]\nold = { package = "egui_extras", version = "0.30" }'):
                with self.subTest(cargo=bad):
                    self.assertTrue(scan(bad))
            for name, body in (
                (host + "src/new.rs", "use egui::Context;"),
                (host + "src/new.rs", '#[cfg(feature = "editor-window")]\nmod old;'),
                (display, source * 3),
                (display, "use egui_extras::TableBuilder;"),
                (lock, package + edge + edge.replace("xgc-host", "xgc-player")),
                (lock, package.replace("0.30.0", "0.31.0") + edge),
                (lock, package + edge + package.replace("egui", "egui_extras")),
                (lock, package + edge + package),
            ):
                with self.subTest(file=name, body=body):
                    self.assertTrue(scan(**{name: body}))
            # 去掉宿主声明后不能留下锁条目或测试入口，即使没有新框架标志。
            for name, body in ((lock, package + edge), (display, source)):
                with self.subTest(leftover=name):
                    self.assertTrue(scan("", **{name: body}))

    def test_editor_framework_cargo_config(self):
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            for name in (".cargo/config.toml", "xgc/.cargo/config", "xgc/.cargo/config.toml"):
                with self.subTest(config=name):
                    path = root / name
                    path.parent.mkdir(parents=True, exist_ok=True)
                    path.write_text('[build]\njobs = 1\n', encoding="utf8")
                    self.assertEqual(editor_ui_conflicts(root, [name]), [])
                    path.write_text('[patch.crates-io]\nview = { package = "egui", path = "../view" }',
                                    encoding="utf8")
                    self.assertTrue(editor_ui_conflicts(root, [name]))

    def test_editor_framework_source_imports(self):
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            for name, source in (
                ("src/lib.rs", "use {egui as ui, std::path::Path};"),
                ("src/lib.rs", "use {std::io, eframe};"),
                ("xgc/vendor/painter/src/lib.rs", "pub use egui::Context;"),
                ("xgc/crates/xgc-host/build.rs", "extern crate egui;"),
            ):
                with self.subTest(file=name, body=source):
                    (root / name).parent.mkdir(parents=True, exist_ok=True)
                    (root / name).write_text(source, encoding="utf8")
                    self.assertTrue(editor_ui_conflicts(root, [name]))

    def test_editor_framework_conflicts(self):
        clean = {
            "xgc/Cargo.toml": '[workspace]\nmembers = ["crates/xgc-ui"]',
            "xgc/crates/xgc-ui/Cargo.toml": '[package]\nname = "xgc-ui"\ndescription = "替换 egui"',
            "xgc/crates/xgc-ui/src/lib.rs": "",
            "render.rs": 'const LABEL: &str = "xgc-ui";',
            "check.rs": 'const FORBIDDEN: &str = "egui";',
        }
        cases = {
            "xgc/editor/Cargo.toml": '[dependencies]\negui = { version = "0.30", optional = true }',
            "xgc/host/Cargo.toml": """[target.'cfg(windows)'.dev-dependencies]
                renderer = { package = "egui-wgpu", version = "0.30" }""",
            "xgc/patch/Cargo.toml": '[patch.crates-io]\neframe = { path = "local" }',
            "xgc/Cargo.lock": '[[package]]\nname = "epaint"',
            "xgc/examples/behaviors-plugin/Cargo.lock": '[[package]]\nname = "emath"',
            "xgc/vendor/eframe/src/lib.rs": "",
            "xgc/editor/main.rs": "fn main() { eframe::run_native(); }",
            "xgc/host/window.rs": '#[cfg(feature = "editor-window")]\nmod editor;',
            "xgc/acceptance/s6/native/prepare.py": 'source = "vendor/eframe"',
        }
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            for name, text in (clean | cases).items():
                (root / name).parent.mkdir(parents=True, exist_ok=True)
                (root / name).write_text(text, encoding="utf8")
            self.assertEqual(editor_ui_conflicts(root, list(clean)), [])
            for name in ["xgc/editor/Cargo.toml", "xgc/patch/Cargo.toml", "xgc/vendor/eframe/src/lib.rs",
                         "xgc/editor/main.rs", "xgc/examples/behaviors-plugin/Cargo.lock"]:
                self.assertTrue(editor_ui_conflicts(root, [name]), name)
            lock = root / "xgc/Cargo.lock"
            for package in ("eframe", "egui-winit", "epaint_default_fonts"):
                lock.write_text(f'[[package]]\nname = "{package}"', encoding="utf8")
                self.assertTrue(editor_ui_conflicts(root, ["xgc/Cargo.lock"]), package)
            lock.write_text(cases["xgc/Cargo.lock"], encoding="utf8")
            # 即使新包只登记在清单里，或只提交了目录，也要拦住旧依赖。
            for marker in ("xgc/Cargo.toml", "xgc/crates/xgc-ui/src/lib.rs"):
                self.assertTrue(editor_ui_conflicts(root, [marker, "xgc/Cargo.lock"]))
            for name in cases:
                with self.subTest(name=name):
                    hits = editor_ui_conflicts(root, [*clean, name])
                    self.assertEqual([path for path, _ in hits], [name])

    def test_repository_contains_no_retired_inputs_or_tools(self):
        forbidden = re.compile(
            r"(^|/)(project\.ron|entity-id-map\.json|[^/]+\.prefab\.ron(?:\.meta)?"
            r"|xgc-migrate|restore-migration-inputs\.ps1|prepare-migration\.ps1"
            r"|migration-components\.json|regenerate-xgc-acceptance\.ps1"
            r"|migration-guide\.md|old-checkpoints\.json|frozen_player\.py)(/|$)"
            r"|/scenes/[^/]+\.ron$|^xgc/tests/support/migration\.rs$", re.I)
        retired = [p for p in self.files if forbidden.search(p)]
        self.assertFalse(retired, retired[:6])
        binaries = [p for p in self.files if Path(p).suffix.lower() in
                    {".dll", ".exe", ".pdb", ".so", ".dylib", ".lib"}]
        self.assertFalse(binaries, binaries[:6])

    def test_active_sources_do_not_reintroduce_the_frozen_engine(self):
        forbidden = re.compile(
            r"xgc[-_]migrate\b|restore-migration-inputs|prepare-migration\.ps1|--plugin-map\b"
            r"|xgame-freeze-\d|\bxgame[-_](editor|game|mcp|core|render|runtime|script|physics|ui)\b"
            r"|\b(?:SampleScene|CharacterDemo|BehaviorsDemo)\b|XGC_SAMPLESCENE_NATIVE|verify_m3_\w+\.py"
            r"|(?:check_migrated|\w+_migrated_project|legacy_(?:logging|look_at))\b"
            r"|\bproject\.ron\b|all_old_component_types|\b(verify-migration|compare-headless)\b"
            r"|\bScenes[/\\][\w/\\-]+\.ron\b|migration-guide\.md|regenerate-xgc-acceptance", re.I)
        hits = []
        for name in self.files:
            path = ROOT / name
            if (name.startswith("xgc/vendor/") or path == Path(__file__).resolve()
                    or path.suffix.lower() not in {".rs", ".py", ".ps1", ".toml", ".lock",
                                                   ".yml", ".cmd", ".md", ".sh", ".lua", ".in", ".wgsl",
                                                   ".log", ".json", ".jsonl", ".txt", ".html", ".ron"}):
                continue
            match = forbidden.search(path.read_text(encoding="utf-8-sig"))
            if match:
                hits.append((name, match[0]))
        self.assertFalse(hits, hits[:10])

    def test_retired_archives_stay_in_git_history(self):
        archived = re.compile(
            r"^Docs/(?:历史/|引擎框架设计(?:-[^/]+)?\.md$|文档整改计划\.md$)"
            r"|^xgc/acceptance/(?:m6-(?:real|samples)/evidence/|real-project/migration/"
            r"|real-project/inputs/(?:harbor-30[01]|lighthouse-350)\.(?:input|json)$"
            r"|showcase-trace-refresh/|frame-\d+\.png$|trace\.txt$"
            r"|m3-mouse/evidence/|[^/]+-20261222[^/]*\.log$)", re.I)
        hits = [name for name in self.files if archived.search(name)]
        self.assertFalse(hits, hits[:8])

    def test_archived_results_are_not_build_inputs(self):
        for name in self.files:
            path = ROOT / name
            if (path == Path(__file__).resolve() or name.startswith("xgc/vendor/")
                    or path.suffix not in {".rs", ".py", ".cmd", ".ps1", ".yml", ".toml"}):
                continue
            source = path.read_text(encoding="utf-8-sig").replace("\\", "/")
            for retired in ("m6-real/evidence/", "m6-samples/evidence/", "m3-mouse/evidence/",
                            "real-project/migration/", "Docs/历史/",
                            "real-project/LanternHarbor/", "frozen-engine", "xgc-migration-inputs"):
                self.assertNotIn(retired, source, f"{name} 仍依赖 {retired}")

    def test_single_engine(self):
        files = subprocess.check_output(
            ["git", "ls-files", "-z", "--", "Cargo.toml", "Cargo.lock", "crates", "examples/spinner-plugin"],
            cwd=ROOT).decode().split("\0")
        self.assertFalse(any(files), f"旧工作区仍有 {len(files) - 1} 个跟踪文件")
        metadata = subprocess.check_output([
            "cargo", "metadata", "--offline", "--locked", "--format-version", "1", "--no-deps",
        ], cwd=ENGINE)
        packages = json.loads(metadata)["packages"]
        self.assertTrue({"xgc-cli", "xgc-editor", "xgc-player"} <= {p["name"] for p in packages})
        for package in packages:
            self.assertTrue(Path(package["manifest_path"]).resolve().is_relative_to(ENGINE))
            for dep in package["dependencies"]:
                if "path" in dep:
                    self.assertTrue(Path(dep["path"]).resolve().is_relative_to(ENGINE), dep["name"])

    def test_project_has_no_old_build_or_runtime(self):
        project = ROOT / "projects/XGame"
        self.assertTrue((project / "project.xgc.in").is_file())
        for old in ("Cargo.toml", "src/lib.rs", "project.ron"):
            self.assertFalse((project / old).exists(), old)
        plugin = tomllib.loads((ENGINE / "examples/behaviors-plugin/Cargo.toml").read_text(encoding="utf8"))
        self.assertIn("cdylib", plugin["lib"]["crate-type"])
        self.assertFalse((ENGINE / "tests/fixtures/XGame/project.ron").exists())

    def test_native_scene_catalog_and_publish_list(self):
        project = ROOT / "projects/XGame"
        template = (project / "project.xgc.in").read_text(encoding="utf8")
        worlds = re.findall(r'\bworld:\s*"([^"]+)"', template)
        self.assertEqual(len(worlds), 4)
        self.assertEqual(len(set(worlds)), 4)
        for name in worlds:
            self.assertRegex(name, r"^scenes/[a-z0-9_-]+\.json$")
            self.assertFalse("XGameEngine" in (project / name).read_text(encoding="utf8"), name)
            self.assertTrue((ENGINE / "acceptance/m6-samples/inputs" /
                             f"{Path(name).stem}.input.txt").is_file(), name)
        self.assertNotIn("entity-id-map.json", (project / "files.txt").read_text(encoding="utf8"))
        self.assertEqual(re.findall(r'\bscene:\s*"([^"]+)"', template), worlds)
        published = (project / "files.txt").read_text(encoding="utf8").splitlines()
        self.assertEqual(len(published), len(set(published)))
        self.assertTrue(set(worlds) <= set(published))
        for name in published:
            self.assertTrue((project / name).is_file(), name)
        self.assertFalse(subprocess.check_output(["git", "ls-files", "--", "tmp", "outputs"], cwd=ROOT))

    def test_default_entry_points_use_xgc(self):
        cmd = (ROOT / "一键构建.cmd").read_text(encoding="ascii")
        self.assertIn("build-release.ps1", cmd)
        for name in ("tools/build-release.ps1", ".github/workflows/ci.yml", ".vscode/launch.json"):
            with self.subTest(name=name):
                content = (ROOT / name).read_text(encoding="utf-8-sig")
                self.assertNotRegex(content, r"\bxgame[-_](editor|game|mcp|project)\b")
                self.assertIn("xgc", content.lower())


if __name__ == "__main__":
    unittest.main()
