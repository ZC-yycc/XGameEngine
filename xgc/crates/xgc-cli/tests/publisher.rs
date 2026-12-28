//! 从命令行创建一次性测试密钥，不向验签端提供私钥或信任包内的声明。

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use xgc_world::{Name, Transform, World};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "xgc-publisher-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        let fixture = Self(dir);
        fs::create_dir(fixture.0.join("source")).unwrap();
        fixture
    }

    fn cli(&self, args: &[&str], code: i32) -> String {
        let output = Command::new(env!("CARGO_BIN_EXE_xgc"))
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(code),
            "{args:?}：{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    fn pack(&self, name: &str) {
        let mut world = World::new();
        world.spawn((Name { value: name.into() }, Transform::default()));
        xgc_store::save_world(&self.0.join("source/scene.json"), &world.world_data()).unwrap();
        self.cli(&["pack", "source/scene.json", "source", "packed"], 0);
    }

    fn key(&self, name: &str) -> String {
        let output = self.cli(&["publisher-keygen", name], 0);
        let key = output.strip_prefix("publisher=").unwrap();
        assert_eq!(key.len(), 64);
        assert!(key.bytes().all(|c| c.is_ascii_hexdigit()));
        key.to_owned()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn publisher_proof_is_required_for_the_selected_release() {
    let fixture = Fixture::new();
    fixture.pack("frozen");
    let key = fixture.key("private.pk8");
    let other = fixture.key("other.pk8");
    let sign = ["sign-package", "packed", "private.pk8", "release.sig"];
    assert_eq!(fixture.cli(&sign, 0), format!("publisher={key}"));
    // 验签时只留下公钥和签名，原始签名不能被重复命令覆盖。
    fixture.cli(&sign, 1);
    fs::remove_file(fixture.0.join("private.pk8")).unwrap();
    let verify = [
        "verify-package",
        "packed",
        "--publisher",
        &key,
        "release.sig",
    ];
    let run = [
        "run-cooked",
        "packed",
        "1",
        "--publisher",
        &key,
        "release.sig",
    ];
    fixture.cli(&verify, 0);
    let frozen = fixture.cli(&["run-cooked", "packed", "1"], 0);
    assert_eq!(fixture.cli(&run, 0), frozen);
    for command in ["verify-package", "run-cooked"] {
        fixture.cli(
            &[command, "packed", "--publisher", &other, "release.sig"],
            1,
        );
        fixture.cli(&[command, "packed", "--publisher", &key, "absent.sig"], 1);
    }

    // 用另一份完全自洽的包替换发布目录，普通验包仍能成功，但旧签名必须失效。
    fixture.pack("candidate");
    fixture.cli(&["run-cooked", "packed", "1"], 0);
    fixture.cli(&verify, 1);
    fixture.cli(&run, 1);
}

#[test]
fn publisher_proof_does_not_replace_file_checks() {
    let fixture = Fixture::new();
    fixture.pack("content");
    let key = fixture.key("private.pk8");
    fixture.cli(&["sign-package", "packed", "private.pk8", "good.sig"], 0);
    // 清单和签名都没变，资产目录本身已不再等于发布物。
    fs::write(fixture.0.join("packed/Worlds/scene.xgcb"), b"damaged").unwrap();
    for command in ["verify-package", "run-cooked"] {
        fixture.cli(&[command, "packed", "--publisher", &key, "good.sig"], 1);
    }
    fixture.cli(&["sign-package", "packed", "private.pk8", "bad.sig"], 1);
    assert!(!fixture.0.join("bad.sig").exists());
}

#[test]
fn publisher_commands_reject_missing_or_duplicate_arguments() {
    let fixture = Fixture::new();
    fixture.cli(&["publisher-keygen", "unused", "extra"], 2);
    assert!(!fixture.0.join("unused").exists());
    fixture.cli(&["sign-package", "packed", "private.pk8"], 2);
    fixture.cli(&["verify-package", "packed"], 2);
    for command in ["verify-package", "run-cooked"] {
        fixture.cli(&[command, "packed", "--publisher", "key"], 2);
        fixture.cli(
            &[
                command,
                "packed",
                "--publisher",
                "key",
                "sig",
                "--publisher",
                "other",
                "sig",
            ],
            2,
        );
    }
}
