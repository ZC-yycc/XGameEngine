//! 从命令行创建一次性测试密钥，不向验签端提供私钥或信任包内的声明。

use std::fs;

#[path = "support/delivery.rs"]
mod delivery;
use delivery::Fixture;

use xgc_world::{Name, Transform, World};

impl Fixture {
    fn new() -> Self {
        Self::with_dirs(&["source"])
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

const PREVIOUS: &str = ".xgc-pack-previous-packed";
const MARKER: &str = ".xgc-pack-transaction";

#[test]
fn recover_requires_the_surviving_release_proof_before_changing_either_side() {
    let f = Fixture::new();
    let key = f.key("private.pk8");
    f.pack("old");
    f.cli(&["sign-package", "packed", "private.pk8", "old.sig"], 0);
    let old = f.cli(&["run-cooked", "packed", "1"], 0);
    let out = f.0.join("packed");
    let previous = f.0.join(PREVIOUS);
    fs::rename(&out, f.0.join("v1")).unwrap();
    f.pack("new");
    f.cli(&["sign-package", "packed", "private.pk8", "new.sig"], 0);
    let new = f.cli(&["run-cooked", "packed", "1"], 0);
    assert_ne!(old, new);
    fs::remove_dir_all(f.0.join("source")).unwrap();
    fs::remove_file(f.0.join("private.pk8")).unwrap();
    fs::rename(&out, f.0.join("v2")).unwrap();
    fs::rename(f.0.join("v1"), &previous).unwrap();
    fs::create_dir(previous.join(MARKER)).unwrap();

    let recover = |sig, code| {
        f.cli(
            &["recover-package", "packed", "--publisher", &key, sig],
            code,
        );
    };
    // 新包还没就位，只能认证旧包。新包签名不能授权移回旧包。
    recover("new.sig", 1);
    assert!(previous.join(MARKER).is_dir() && !out.exists());
    recover("old.sig", 0);
    assert!(!previous.exists() && !out.join(MARKER).exists());
    assert_eq!(f.cli(&["run-cooked", "packed", "1"], 0), old);

    fs::create_dir(out.join(MARKER)).unwrap();
    fs::rename(&out, &previous).unwrap();
    fs::rename(f.0.join("v2"), &out).unwrap();
    recover("old.sig", 1);
    assert!(previous.join(MARKER).is_dir() && out.is_dir());
    recover("new.sig", 0);
    recover("new.sig", 0);
    assert!(!previous.exists() && !out.join(MARKER).exists());
    assert_eq!(f.cli(&["run-cooked", "packed", "1"], 0), new);
}

#[test]
fn recover_rejects_damage_conflicts_and_placeholders_without_cleanup() {
    let f = Fixture::new();
    let out = f.0.join("packed");
    let previous = f.0.join(PREVIOUS);
    let recover = |code| f.cli(&["recover-package", "packed"], code);
    recover(1);
    assert!(!out.exists());
    fs::create_dir(&out).unwrap();
    fs::create_dir(out.join(MARKER)).unwrap();
    recover(1);
    assert!(out.join(MARKER).is_dir());
    fs::write(f.0.join("source/a.lua"), b"asset").unwrap();
    f.cli(&["cook", "source", "packed"], 0);
    fs::create_dir(out.join(MARKER)).unwrap();
    fs::write(out.join("a.lua"), b"wrong").unwrap();
    recover(1);
    assert!(out.join(MARKER).is_dir());
    fs::write(out.join("a.lua"), b"asset").unwrap();
    fs::rename(&out, &previous).unwrap();
    f.cli(&["recover-package", "packed", "--publisher", "key"], 2);
    f.cli(&["recover-package", "packed", "--extra"], 2);
    assert!(previous.join(MARKER).is_dir() && !out.exists());
    recover(0);
    f.cli(&["recover-package", "packed/nested"], 1);
    assert!(!out.join(".xgc-pack.lock").exists());
    fs::rename(&out, &previous).unwrap();
    recover(1);
    assert_eq!(fs::read(previous.join("a.lua")).unwrap(), b"asset");
}

#[test]
fn recover_preserves_both_versions_on_kind_mismatch_or_corruption() {
    let f = Fixture::new();
    let out = f.0.join("packed");
    let previous = f.0.join(PREVIOUS);
    f.pack("playable");
    fs::rename(&out, f.0.join("playable")).unwrap();
    fs::write(f.0.join("source/a.lua"), b"old").unwrap();
    f.cli(&["cook", "source", "packed"], 0);
    fs::rename(&out, &previous).unwrap();
    fs::create_dir(previous.join(MARKER)).unwrap();
    fs::rename(f.0.join("playable"), &out).unwrap();
    f.cli(&["recover-package", "packed"], 1);
    assert!(out.join("Worlds/scene.xgcb").is_file());
    assert!(previous.join(MARKER).is_dir());

    fs::rename(&out, f.0.join("playable")).unwrap();
    fs::write(f.0.join("source/a.lua"), b"new").unwrap();
    f.cli(&["cook", "source", "next"], 0);
    fs::rename(f.0.join("next"), &out).unwrap();
    for (side, original) in [(&previous, b"old"), (&out, b"new")] {
        fs::write(side.join("a.lua"), b"bad").unwrap();
        f.cli(&["recover-package", "packed"], 1);
        assert!(previous.join(MARKER).is_dir() && out.is_dir());
        assert_eq!(fs::read(side.join("a.lua")).unwrap(), b"bad");
        fs::write(side.join("a.lua"), original).unwrap();
    }
    f.cli(&["recover-package", "packed"], 0);
    assert!(!previous.exists());
    assert_eq!(fs::read(out.join("a.lua")).unwrap(), b"new");
}
