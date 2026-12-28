//! 交付测试各自独占工作目录，签发、烹饪、还原和清理不能碰到别的用例。

use std::fs;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

pub struct Fixture(pub PathBuf);

impl Fixture {
    pub fn with_dirs(dirs: &[&str]) -> Self {
        let fixture = Self::reserve(Self::candidate());
        for name in dirs {
            fs::create_dir(fixture.0.join(name)).unwrap();
        }
        fixture
    }

    fn candidate() -> PathBuf {
        // 同一时钟刻度能启动多个用例。序号仅用于减少碰撞，归属必须由独占创建确定。
        static NEXT: AtomicU64 = AtomicU64::new(0);
        std::env::temp_dir().join(format!(
            "xgc-delivery-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ))
    }

    pub fn reserve(mut dir: PathBuf) -> Self {
        loop {
            match fs::create_dir(&dir) {
                Ok(()) => return Self(dir),
                // 进程号可能被复用。已有目录即使为空也不能认领，更不能由 Drop 清理。
                Err(error) if error.kind() == ErrorKind::AlreadyExists => dir = Self::candidate(),
                Err(error) => panic!("不能创建测试目录 {}：{error}", dir.display()),
            }
        }
    }

    pub fn cli(&self, args: &[&str], code: i32) -> String {
        let result = Command::new(env!("CARGO_BIN_EXE_xgc"))
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap();
        assert_eq!(
            result.status.code(),
            Some(code),
            "{args:?}：{}",
            String::from_utf8_lossy(&result.stderr)
        );
        String::from_utf8(result.stdout).unwrap().trim().to_owned()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
