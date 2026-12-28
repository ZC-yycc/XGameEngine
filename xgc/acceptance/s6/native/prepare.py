"""核验封存工况和锁版依赖，生成小型隔离工作区。缺省只检查，不构建。"""

import argparse
import hashlib
import io
import json
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tarfile
import tomllib

sys.dont_write_bytecode = True
from patch_painter import once, patch_painter

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
SOURCE = ROOT / "xgc"
OUTPUTS = ROOT / "tmp/xgc-s6-native"
sys.path.insert(0, str(HERE.parents[1]))
from editor import INPUTS
from program_image import digest as sha256_file
from series import executable

CACHE = Path.home() / ".cargo/registry/cache/index.crates.io-1949cf8c6b5b557f"
PACKAGES = {"egui-wgpu": "0.30.0", "wgpu-hal": "23.0.1"}
APP = "crates/xgc-editor/src/app.rs"
GPU = "crates/xgc-render/src/gpu/timestamps.rs"
EFRAME = "vendor/eframe/src/lib.rs"
INTEGRATION = "vendor/eframe/src/native/wgpu_integration.rs"
WGPU_PAINTER = "vendor/egui-wgpu/src/winit.rs"
REGISTRY = 'source = "registry+https://github.com/rust-lang/crates.io-index"\n'
CAP = 64 * 1024 * 1024


def source_text(files, relative_path):
    return files[relative_path].decode().replace("\r\n", "\n")


def verify_city(city):
    for name, digest in INPUTS.items():
        path = city / name
        if sha256_file(path) != digest:
            raise ValueError(f"不匹配正式 S6 封存样本：{path}")


def isolate_lock(original, display):
    packages = tomllib.loads(original)["package"]
    expected = {**PACKAGES, "eframe": "0.30.0", "wgpu": "23.0.1", "wgpu-core": "23.0.1", "winit": "0.30.13"}
    if display:
        expected["ash"] = "0.38.0+1.3.281"
    for name, version in expected.items():
        if [p["version"] for p in packages if p["name"] == name] != [version]:
            raise ValueError(f"依赖改版，需重新核对 S6 插桩：{name}")
    digests = {}
    patched = original
    for name in (PACKAGES if display else ("egui-wgpu",)):
        entry = next(p for p in packages if p["name"] == name)
        if REGISTRY != f'source = "{entry["source"]}"\n':
            raise ValueError(f"{name} 来源与锁版 registry 不一致")
        digest = digests[name] = entry["checksum"]
        original_entry = f'\nname = "{name}"\nversion = "{PACKAGES[name]}"\n'
        patched = once(patched, original_entry + REGISTRY + f'checksum = "{digest}"\n', original_entry)
    patched_packages = tomllib.loads(patched)["package"]
    expected_packages = [({k: v for k, v in pkg.items() if k not in {"source", "checksum"}} if pkg["name"] in digests else pkg)
                         for pkg in packages]
    if patched_packages != expected_packages:
        raise ValueError("隔离锁变更超出指定依赖的来源与校验值")
    return patched, digests


def unpack_package(archive, name, expected_digest):
    crate = f"{name}-{PACKAGES[name]}"
    if archive.stat().st_size > 1024 * 1024:
        raise ValueError(f".crate 文件超过隔离包的上限：{archive}")
    package = archive.read_bytes()
    if hashlib.sha256(package).hexdigest() != expected_digest:
        raise ValueError(f".crate 校验与原始锁不符：{archive}")
    contents = {}
    with tarfile.open(fileobj=io.BytesIO(package), mode="r:gz") as tar:
        for member in tar.getmembers():
            parts = member.name.split("/")
            if not member.isfile() or parts[0] != crate or len(parts) < 2 or any(part in {"", ".", ".."} or ":" in part or "\\" in part for part in parts):
                raise ValueError(f"不安全的 .crate 成员：{member.name}")
            dest = f"vendor/{name}/" + "/".join(parts[1:])
            if member.size > 1024 * 1024 or dest in contents:
                raise ValueError(f".crate 存在异常的成员：{member.name}")
            with tar.extractfile(member) as stream:
                contents[dest] = stream.read()
    package = tomllib.loads(contents[f"vendor/{name}/Cargo.toml"].decode())["package"]
    if (package["name"], package["version"]) != (name, PACKAGES[name]):
        raise ValueError("隔离 path patch 不匹配 Cargo.lock package")
    return contents


def patch_app(original):
    app = once(original, "mod toolbar;", "mod toolbar;\n#[cfg(windows)]\nmod native_s6;")
    app = once(app, "    tree: outliner::Tree,", "    tree: outliner::Tree,\n    #[cfg(windows)]\n    native_s6_stats: Option<xgc_render::RenderStats>,")
    app = once(app, "            tree: outliner::Tree::default(),", "            tree: outliner::Tree::default(),\n            #[cfg(windows)]\n            native_s6_stats: None,")
    tail = '        result\n            .map(|_| ())\n            .map_err(|err| format!("视口渲染失败：{err}"))'
    app = once(app, tail, '''        #[cfg(windows)]
        { self.native_s6_stats = result.as_ref().ok().copied(); }
''' + tail)
    # S6 封存负载固定为 800×450，隔离采样程序显式指定尺寸，避免改变对照的像素量。
    app = once(app, "fn render_size(&self, ui: &egui::Ui)", "fn render_size(&self, _ui: &egui::Ui)")
    app = once(app, "        let size = ui.available_size() * ui.ctx().pixels_per_point();",
               "        let size = egui::vec2(800., 450.);")
    signature = "pub fn run(path: Option<PathBuf>, trust: NativePluginTrust<'_>) -> eframe::Result {"
    return once(app, signature, signature + '''
    #[cfg(windows)]
    if let Some(mode) = std::env::var_os("XGC_S6_WINDOW_MODE") {
        return native_s6::run(path, trust, mode);
    }''')


def patch_viewport_ticks(original):
    signature = "    pub fn finish_pass_timings(&mut self) -> Result<Vec<GpuPassTiming>, GpuError> {"
    prefix, after = original.split(signature, 1)
    capture, timing = after.split("        let origin = *ticks.iter().min().unwrap();\n", 1)
    capture = '''    pub fn finish_pass_ticks(&mut self) -> Result<Vec<(&'static str, [u64; 2])>, GpuError> {''' + capture + '''        Ok(records.labels.into_iter().zip(ticks.chunks_exact(2))
            .map(|(label, pair)| (label, [pair[0], pair[1]])).collect())
    }

'''
    timing = signature + '''
        let ticks = self.finish_pass_ticks()?;
        let Some(origin) = ticks.iter().flat_map(|(_, pair)| pair).copied().min() else {
            return Ok(Vec::new());
        };
''' + timing
    timing = once(timing, '''        records
            .labels
            .into_iter()
            .zip(ticks.chunks_exact(2))''', '''        ticks.into_iter()''')
    return prefix + capture + once(timing, "    fn read_timestamps(", "    pub fn read_timestamps(")


def patch_eframe_paint(original):
    update = "        let full_output = integration.update(app.as_mut(), viewport_ui_cb.as_deref(), raw_input);"
    module = once(original, update, "        let s6_update_start = Instant::now();\n" + update
        + "\n        let s6_update_wall = s6_update_start.elapsed();")
    tessellate = "        let clipped_primitives = egui_ctx.tessellate(shapes, pixels_per_point);"
    module = once(module, tessellate, "        crate::xgc_s6_surface::dispatch(egui_ctx, window, &shapes);\n        let s6_tessellate_start = Instant::now();\n" + tessellate
        + "\n        let s6_tessellate_wall = s6_tessellate_start.elapsed();")
    call = '''        let vsync_secs = painter.paint_and_update_textures(
            viewport_id,
            pixels_per_point,
            app.clear_color(&egui_ctx.style().visuals),
            &clipped_primitives,
            &textures_delta,
            screenshot_commands,
        );'''
    return once(module, call, '''        let vsync_secs = if let Some(request) = crate::xgc_s6_surface::take(egui_ctx) {
            assert_eq!(viewport_id, ViewportId::ROOT);
            assert!(screenshot_commands.is_empty(), "S6 拒绝改绑截图纹理");
            let pending = request.prepare(window, pixels_per_point, &clipped_primitives, s6_update_wall, s6_tessellate_wall);
            let start = Instant::now();
            let timing = painter.paint_xgc_surface_frame(
                viewport_id,
                pixels_per_point,
                app.clear_color(&egui_ctx.style().visuals),
                &clipped_primitives,
                &textures_delta,
                pending.timestamp_writes(),
            ).expect("未完成原生交换链合成与 present");
            let wall = start.elapsed();
            let vsync_secs = (timing.acquire_wall + timing.submit_wall + timing.present_wall).as_secs_f32();
            pending.finish(timing, wall);
            vsync_secs
        } else {
''' + "\n".join("    " + line for line in call.replace("let vsync_secs = ", "").rstrip(";").splitlines()) + "\n        };")


def overlay(files, patched_lock, original_source):
    manifest = source_text(files, "Cargo.toml")
    if tomllib.loads(manifest)["patch"]["crates-io"] != {"eframe": {"path": "vendor/eframe"}}:
        raise ValueError("原工作区的 path patches 已变，请复核")
    eframe = once(source_text(files, EFRAME), "pub use {egui_wgpu, wgpu};", '''pub use {egui_wgpu, wgpu};

/// 隔离构建的 S6 原生交换链采样接线。
#[cfg(all(feature = "wgpu", not(target_arch = "wasm32")))]
#[doc(hidden)]
pub mod xgc_s6_surface;''')
    return {
        "Cargo.toml": manifest.rstrip() + '\negui-wgpu = { path = "vendor/egui-wgpu" }\n',
        "Cargo.lock": patched_lock,
        APP: patch_app(source_text(files, APP)),
        GPU: patch_viewport_ticks(source_text(files, GPU)),
        EFRAME: eframe,
        INTEGRATION: patch_eframe_paint(source_text(files, INTEGRATION)),
        WGPU_PAINTER: patch_painter(original_source),
        "crates/xgc-editor/src/app/native_s6/actions.rs": (HERE / "actions.rs").read_text(encoding="utf-8"),
        "crates/xgc-editor/src/app/native_s6.rs": (HERE / "native_s6.rs").read_text(encoding="utf-8"),
        "vendor/eframe/src/xgc_s6_surface.rs": (HERE / "surface_probe.rs").read_text(encoding="utf-8"),
    }


def source_files():
    raw = subprocess.check_output(["git", "--no-optional-locks", "ls-files", "-z", "--cached", "--others",
                                  "--exclude-standard", "--", "xgc"], cwd=ROOT)
    names = {name[4:] for name in raw.decode("utf-8").split("\0") if name.startswith("xgc/")}
    paths = {}
    for name in sorted(names):
        if name not in {"Cargo.toml", "Cargo.lock"} and not name.startswith(("crates/", "vendor/eframe/")):
            continue
        path = SOURCE / name
        if not path.exists():  # 未提交的生产工作树可以删除已跟踪文件。
            continue
        if not path.is_file() or path.is_symlink() or path.resolve() != path:
            raise ValueError(f"工作区输入含链接或非普通文件：{path}")
        paths[name] = path.read_bytes()
    if not {"Cargo.toml", "Cargo.lock", APP, GPU, EFRAME, INTEGRATION}.issubset(paths):
        raise ValueError("隔离工作区缺少 Rust 源码或清单")
    return paths


def write_snapshot(tag, files, vendored, changes, digests):
    dest = OUTPUTS / tag / "xgc"
    if OUTPUTS.resolve() != OUTPUTS or dest.parent.exists() or dest.parent.is_symlink():
        raise ValueError(f"需要未使用的隔离目录：{dest.parent}")
    dest.mkdir(parents=True)
    for name, data in (files | vendored | changes).items():
        target = dest / name
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(data)
    provenance = {
        "fixture": INPUTS,
        "package_archive_sha256": digests,
        "source_sha256": {name: hashlib.sha256(data).hexdigest() for name, data in files.items()},
        "patched_sha256": {name: hashlib.sha256(data).hexdigest() for name, data in changes.items()},
    }
    (dest.parent / "inputs.json").write_text(json.dumps(provenance, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    return dest


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--prepare", metavar="LABEL", help="在 tmp/xgc-s6-native/LABEL/xgc 下生成，不覆盖已有目录")
    parser.add_argument("--build", action="store_true", help="准备后离线构建并校验隔离程序")
    parser.add_argument("--display", action="store_true", help="只构建 Windows Vulkan 逐帧显示验收程序")
    for name, version in PACKAGES.items():
        parser.add_argument(f"--{name}-crate", type=Path, default=CACHE / f"{name}-{version}.crate", help="本机已缓存的 .crate 原包")
    parser.add_argument("--city", type=Path, required=True, help="同一份封存 S6 工况，严格核对文件哈希")
    args = parser.parse_args()
    if args.build and not args.prepare:
        parser.error("--build 需要 --prepare")
    if args.prepare and (not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9_-]{0,39}", args.prepare)
                         or Path(args.prepare).is_reserved()):
        parser.error("--prepare 需要普通短英文、数字、连字符和下划线")
    city = args.city.resolve(strict=True)
    verify_city(city)
    files = source_files()
    lock, digests = isolate_lock(source_text(files, "Cargo.lock"), args.display)
    vendored = {}
    for name, digest in digests.items():
        archive = getattr(args, name.replace("-", "_") + "_crate").resolve(strict=True)
        vendored.update(unpack_package(archive, name, digest))
    edits = overlay(files, lock, source_text(vendored, WGPU_PAINTER))
    if args.display:
        from patch_display import patch_display
        patch_display(edits, vendored, (HERE / "display.rs").read_text(encoding="utf-8"))
    changes = {k: v.encode() for k, v in edits.items()}
    tree = files | vendored | changes
    size = sum(map(len, tree.values()))
    if size > CAP:
        raise ValueError(f"复制体积 {size} 字节超过 {CAP} 字节")
    print(f"source_files={len(files)} registry_files={len(vendored)} patched_files={len(changes)} output_bytes={size}")
    print(f"archive_sha256={digests} fixture={city}")
    if args.prepare:
        dest = write_snapshot(args.prepare, files, vendored, changes, digests)
        print(f"prepared={dest}")
        if args.build:
            binary = executable(["build", "--manifest-path", str(dest / "Cargo.toml"),
                                 "-p", "xgc-editor", "--bin", "xgc-editor", "--release"], "xgc-editor")
            expected = sha256_file(binary)
            frozen = dest.parent / "window.exe"
            shutil.copyfile(binary, frozen)
            if sha256_file(frozen) != expected:
                raise ValueError("隔离程序复制后摘要不符")
            frozen.with_suffix(".sha").write_text(expected + "\n", encoding="ascii")
            print(f"binary={frozen} sha256={expected}")


if __name__ == "__main__":
    main()
