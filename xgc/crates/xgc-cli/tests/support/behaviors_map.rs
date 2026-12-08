//! 体检及迁移 CLI 只应读取真实描述，不装载这个故意不是 DLL 的测试文件。

use std::fs;
use std::path::{Path, PathBuf};

const METADATA: &[u8] = include_bytes!("../../../../examples/behaviors-plugin/plugin.json");
const COMPONENTS: &str =
    include_str!("../../../../examples/behaviors-plugin/migration-components.json");

pub fn prepare(root: &Path) -> PathBuf {
    let library = b"not a PE; only offline verification is allowed";
    let digest = |bytes: &[u8]| -> String {
        xgc_base::sha256(bytes)
            .unwrap()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    };
    fs::create_dir_all(root.join("Plugins")).unwrap();
    fs::write(root.join("Plugins/behaviors.json"), METADATA).unwrap();
    fs::write(root.join("Plugins/behaviors.dll"), library).unwrap();
    let map = serde_json::json!({
        "format_version": 1,
        "native_plugins": [{
            "metadata": "Plugins/behaviors.json", "library": "Plugins/behaviors.dll",
            "metadata_sha256": digest(METADATA), "library_sha256": digest(library),
        }],
        "components": serde_json::from_str::<serde_json::Value>(COMPONENTS).unwrap(),
    });
    let path = root.join("map.json");
    fs::write(&path, serde_json::to_vec(&map).unwrap()).unwrap();
    path
}
