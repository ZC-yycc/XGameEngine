//! 在真实进程中检查只读入口，失败时也不得创建锁文件、截图或偏好。
#[path = "../../../tests/support/scratch.rs"]
mod scratch;

use scratch::Scratch;
use std::{fs, path::Path, process::Command};
use xgc_store::ProjectSession;
use xgc_world::{Name, World};

fn run(root: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xgc-editor"));
    cmd.current_dir(root)
        .env("LOCALAPPDATA", root)
        .env("APPDATA", root)
        .env("XDG_STATE_HOME", root);
    cmd
}

#[test]
fn inspect_native_project_without_touching_files_or_creating_preferences() {
    let tmp = Scratch::new();
    let root = tmp.0.join("工程 A");
    let mut world = World::new();
    world.spawn((Name {
        value: "作者".into(),
    },));
    drop(ProjectSession::create(&root, "Main", &world, &[]).unwrap());
    let lock = root.join(".xgc-project.lock");
    if lock.exists() {
        fs::remove_file(&lock).unwrap();
    }
    let snapshot = || {
        ["project.xgc", "input.ron", "scenes/Main.json"].map(|name| {
            let path = root.join(name);
            (
                fs::read(&path).unwrap(),
                fs::metadata(path).unwrap().modified().unwrap(),
            )
        })
    };
    let before = snapshot();
    for base in [root.clone(), root.join("scenes"), root.join("new/child")] {
        let target = base.join("capture.png");
        let out = run(&tmp.0)
            .arg(&root)
            .arg("--ui-shot")
            .arg(&target)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2), "{out:?}");
        assert!(String::from_utf8(out.stderr)
            .unwrap()
            .contains("outside the project"));
        assert!(!target.exists() && !lock.exists());
        assert!(!root.join("new").exists());
        assert_eq!(snapshot(), before);
    }
    for path in [
        root.clone(),
        root.join("project.xgc"),
        root.join("scenes/Main.json"),
    ] {
        let out = run(&tmp.0).arg("--headless").arg(path).output().unwrap();
        assert!(out.status.success(), "{out:?}");
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(
            text.starts_with(&format!(
                "xgc-editor headless entities=1 state_hash={:016x} ",
                world.state_hash()
            )),
            "{text}"
        );
        assert!(!lock.exists());
        assert_eq!(snapshot(), before);
        assert_eq!(fs::read_dir(&tmp.0).unwrap().count(), 1);
    }
}

#[test]
fn invalid_requests_fail_before_writing_output() {
    let tmp = Scratch::new();
    for args in [
        &["--unknown"][..],
        &["missing"],
        &["--headless", "missing"],
        &[
            "--headless",
            "--ui-shot",
            "out.png",
            "--ui-size",
            "1440x900",
        ],
        &["--ui-shot", "out.png", "--ui-size", "0x900"],
        &["--ui-shot", "out.json"],
        &["--ui-shot", "out.png", "missing"],
        &["--ui-shot", "out.png", "--ui-size", "4294967295x900"],
        &["--headless", "--trust-native-plugin", "invalid"],
    ] {
        let out = run(&tmp.0).args(args).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{out:?}");
        assert!(out.stdout.is_empty() && !out.stderr.is_empty());
        assert_eq!(fs::read_dir(&tmp.0).unwrap().count(), 0);
    }
}
