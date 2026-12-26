//! 并行集成测试只使用自己独占创建的目录。各测试进程以 PID 区分，
//! 同一进程同一时钟刻度上的名字冲突由文件系统原子裁决。
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

pub(crate) struct Scratch(pub(crate) PathBuf);

impl Scratch {
    pub(crate) fn new() -> Self {
        Self::at(SystemTime::now())
    }

    pub(crate) fn at(now: SystemTime) -> Self {
        let nonce = now.duration_since(UNIX_EPOCH).unwrap().as_nanos();
        // Windows 上多个测试能读到同一时钟值。只清理自己创建成功的目录。
        let root = std::env::temp_dir();
        for n in 0_u64.. {
            let dir = root.join(format!("xgc-test-{}-{nonce}-{n}", std::process::id()));
            match fs::create_dir(&dir) {
                Ok(()) => return Self(dir),
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(err) => panic!("创建 {} 失败，{err}", dir.display()),
            }
        }
        unreachable!()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
