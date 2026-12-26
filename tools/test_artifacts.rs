//! 仅供根工作区验收测试使用。Cargo 的测试执行目录深度会变化，
//! 预构建的插件和编辑器始终由当前测试的构建配置决定，不能向其他配置找旧产物。

use std::path::{Path, PathBuf};

pub fn profile_dir() -> PathBuf {
    let exe = std::env::current_exe().expect("拿测试程序路径");
    locate(&exe)
        .expect("测试程序不在工作区的 debug 或 release 目录下")
        .to_owned()
}

fn locate(exe: &Path) -> Option<&Path> {
    exe.ancestors().skip(1).find(|p| {
        matches!(
            p.file_name().and_then(|s| s.to_str()),
            Some("debug" | "release")
        )
    })
}

#[test]
fn profile_is_independent_of_test_binary_depth() {
    for path in [
        "custom/debug/deps/example.exe",
        "custom/debug/build/xgame/key/out/example.exe",
    ] {
        assert_eq!(locate(Path::new(path)), Some(Path::new("custom/debug")));
    }
    assert_eq!(
        locate(Path::new("debug/release/build/tests/out/a.exe")),
        Some(Path::new("debug/release"))
    );
    assert!(locate(Path::new("custom/deps/a.exe")).is_none());
}
