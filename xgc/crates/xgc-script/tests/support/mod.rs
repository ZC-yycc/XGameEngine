use std::io::ErrorKind;
use std::path::PathBuf;

/// 同一进程的并行测试可能读到相同时间。独占创建才取得清理权，旧目录也不能复用。
pub fn script_dir(label: &str) -> PathBuf {
    let root = std::env::temp_dir();
    let pid = std::process::id();
    let mut slot = 0u64;
    loop {
        let dir = root.join(format!("xgc_{label}_{pid}_{slot}"));
        match std::fs::create_dir(&dir) {
            Ok(()) => return dir,
            Err(err) if err.kind() == ErrorKind::AlreadyExists => slot += 1,
            Err(err) => panic!("创建脚本测试目录 {} 失败：{err}", dir.display()),
        }
    }
}
