//! 只有发布子进程被硬终止，才同时覆盖未运行的析构和系统回收的文件锁。

use std::env;
use std::fs::{self, OpenOptions, TryLockError};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use super::{marker_exists, previous_path, recover_package, Staging, LOCK, STAGING_PREFIX};
use crate::cook::{
    apply_delta, cook_project, cook_project_with_prefab_dependencies, verify_manifest, CookRuntime,
};

const CHILD: &str = "XGC_TEST_PUBLISH_CUT";
const DELTA: &str = "XGC_TEST_PUBLISH_DELTA";
const READY: &str = "ready";
static STOP: OnceLock<String> = OnceLock::new();

pub(super) fn checkpoint(phase: &str) {
    if STOP.get().map(String::as_str) == Some(phase) {
        fs::create_dir(READY).unwrap();
        // 父进程只持有管道，不发数据。它意外退出时子进程也不能一直占锁。
        let _ = io::stdin().read_exact(&mut [0]);
        panic!("发布子进程未在 {phase} 被终止");
    }
}

#[test]
fn recover_after_process_kill() {
    if let Ok(phase) = env::var(CHILD) {
        let root = env::current_dir().unwrap();
        assert!(super::internal_directory(&root) && marker_exists(&root).unwrap());
        let out = root.join("package");
        let delta = PathBuf::from(env::var_os(DELTA).unwrap());
        STOP.set(phase).unwrap();
        apply_delta(&out, &delta, &out, None).unwrap();
        panic!("增量发布没有命中指定中断点");
    }

    for phase in ["marked", "moved", "published", "retired"] {
        let sender = Staging::new(&env::temp_dir()).unwrap();
        let receiver = Staging::new(&env::temp_dir()).unwrap();
        let source = sender.0.join("source");
        let delta = sender.0.join("delta");
        let out = receiver.package();
        let previous = previous_path(&out).unwrap();
        fs::create_dir(&source).unwrap();
        fs::write(source.join("a.lua"), b"return 1").unwrap();
        let old = cook_project(&source, &out).unwrap();
        fs::write(source.join("a.lua"), b"return 2").unwrap();
        let new = cook_project_with_prefab_dependencies(
            &source,
            &delta,
            Some(&out.join(super::MANIFEST)),
            CookRuntime::default(),
            |_, _| unreachable!("无项目着色器"),
            |_, _, _| unreachable!("无预制体"),
        )
        .unwrap();

        kill_publisher(&receiver.0, &delta, phase);
        drop(sender);
        assert!(!source.exists() && !delta.exists());
        let committed = matches!(phase, "published" | "retired");
        let held = matches!(phase, "moved" | "published");
        assert_eq!(out.is_dir(), phase != "moved", "{phase}");
        assert_eq!(marker_exists(&out).unwrap(), phase == "marked", "{phase}");
        assert_eq!(previous.is_dir(), held, "{phase}");
        assert_eq!(marker_exists(&previous).unwrap(), held, "{phase}");
        let orphan = fs::read_dir(&receiver.0)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|p| {
                p.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with(STAGING_PREFIX)
            })
            .expect("硬终止后应仍有本次发布的私有暂存目录");
        let retired = orphan.join("previous");
        assert_eq!(retired.is_dir(), phase == "retired", "{phase}");

        // 转正前恢复旧包，转正后保留新包。再次恢复不能误删其他事务的私有目录。
        let expected = if committed { new } else { old };
        let bytes = if committed { b"return 2" } else { b"return 1" };
        for _ in 0..2 {
            assert_eq!(recover_package(&out, None).unwrap(), expected, "{phase}");
            assert_eq!(verify_manifest(&out).unwrap().as_ref(), Some(&expected));
            assert_eq!(fs::read(out.join("a.lua")).unwrap(), bytes, "{phase}");
            assert!(
                !previous.exists() && !marker_exists(&out).unwrap(),
                "{phase}"
            );
            assert!(marker_exists(&orphan).unwrap(), "{phase}");
            assert_eq!(retired.is_dir(), phase == "retired", "{phase}");
        }
    }
}

fn kill_publisher(root: &Path, delta: &Path, phase: &str) {
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .open(root.join(LOCK))
        .unwrap();
    let ready = root.join(READY);
    let mut child = Command::new(env::current_exe().unwrap())
        .args([
            "--exact",
            "cook::publish::crash::recover_after_process_kill",
        ])
        .current_dir(root)
        .env(CHILD, phase)
        .env(DELTA, delta)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();

    let deadline = Instant::now() + Duration::from_secs(30);
    while !ready.is_dir() && Instant::now() < deadline && matches!(child.try_wait(), Ok(None)) {
        std::thread::sleep(Duration::from_millis(10));
    }
    // 断言留在回收子进程之后，超时也不向下一条测试泄漏仍在等待的发布者。
    let locked = matches!(lock.try_lock(), Err(TryLockError::WouldBlock));
    let killed = child.kill();
    let status = child.wait().unwrap();
    assert!(ready.is_dir() && locked, "{phase} 未持锁就绪，{status}");
    killed.unwrap();
    assert!(!status.success(), "{phase}");
    lock.try_lock().unwrap();
}
