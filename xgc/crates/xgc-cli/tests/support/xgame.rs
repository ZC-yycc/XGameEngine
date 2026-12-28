//! 只从源码清单列出的文件组装项目。测试不依赖开发机上已安装的 DLL 或已编辑的清单。

use std::fs;
use std::path::Path;

pub fn prepare(root: &Path) {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../projects/XGame");
    for name in fs::read_to_string(source.join("files.txt"))
        .unwrap()
        .lines()
    {
        let relative = xgc_base::path::normalize_project_relative(name).unwrap();
        let file = root.join(&relative);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::copy(source.join(relative), file).unwrap();
    }
    let template = fs::read_to_string(source.join("project.xgc.in")).unwrap();
    prepare_manifest(root, &template);
}

// 体检读取描述、核验文件身份，但不得加载测试库。
#[cfg(windows)]
fn prepare_manifest(root: &Path, template: &str) {
    let library = b"not a PE; only offline verification is allowed";
    let metadata = include_bytes!("../../../../examples/behaviors-plugin/plugin.json");
    let digest = |bytes: &[u8]| -> String {
        xgc_base::sha256(bytes)
            .unwrap()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    };
    fs::create_dir(root.join("Plugins")).unwrap();
    fs::write(root.join("Plugins/behaviors.json"), metadata).unwrap();
    fs::write(root.join("Plugins/behaviors.dll"), library).unwrap();
    let text = template
        .replace("@METADATA_SHA256@", &digest(metadata))
        .replace("@LIBRARY_SHA256@", &digest(library));
    fs::write(root.join("project.xgc"), text).unwrap();
}

// 非 Windows 的接力回归只取角色和 HUD，两者都不使用原生插件。
#[cfg(not(windows))]
fn prepare_manifest(root: &Path, template: &str) {
    let path = root.join("project.xgc.in");
    let placeholder = "0".repeat(64);
    let text = template
        .replace("@METADATA_SHA256@", &placeholder)
        .replace("@LIBRARY_SHA256@", &placeholder);
    fs::write(&path, text).unwrap();
    let mut manifest = xgc_store::load_project(&path).unwrap();
    manifest.native_plugins.clear();
    xgc_store::save_project(&root.join("project.xgc"), &manifest).unwrap();
}
