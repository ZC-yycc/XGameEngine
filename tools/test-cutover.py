"""主线只构建原生项目。把测试、文档和脚本也纳入检查，避免重新依赖仓库历史。"""

import json
from pathlib import Path
import re
import subprocess
import tomllib
import unittest


ROOT = Path(__file__).resolve().parents[1]
ENGINE = ROOT / "xgc"


def repository_files():
    paths = subprocess.check_output(
        ["git", "ls-files", "-z", "--cached", "--others", "--exclude-standard"], cwd=ROOT
    ).decode().split("\0")
    return [name for name in paths if name and (ROOT / name).is_file()]


class ProductTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.files = repository_files()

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
