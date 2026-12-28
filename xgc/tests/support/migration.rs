//! 只在运行旧格式迁移回归时取冻结输入。编译和正式项目加载都不依赖历史样本。

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub fn root() -> &'static Path {
    static ROOT: OnceLock<PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(3)
            .expect("测试应位于 xgc/crates 下");
        let input = repo.join("tmp/xgc-migration-inputs/XGame");
        #[cfg(windows)]
        if !input.exists() {
            let status = std::process::Command::new("powershell.exe")
                .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
                .arg(repo.join("tools/restore-migration-inputs.ps1"))
                .status()
                .expect("启动迁移输入还原脚本失败");
            assert!(status.success(), "还原迁移输入失败：{status}");
        }
        assert!(
            input.join("project.ron").is_file(),
            "请先运行 tools/restore-migration-inputs.ps1 准备冻结迁移样本"
        );
        input
    })
}
