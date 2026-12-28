"""检查实际交付树。旧工程只允许通过冻结版本构建，迁移输入只作测试数据。"""

import json
from pathlib import Path
import subprocess
import tomllib
import unittest


ROOT = Path(__file__).resolve().parents[1]
ENGINE = ROOT / "xgc"


class ProductTests(unittest.TestCase):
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

    def test_migration_data_is_not_a_product(self):
        scripts = ROOT / "tools/restore-migration-inputs.ps1"
        self.assertTrue(scripts.is_file())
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
