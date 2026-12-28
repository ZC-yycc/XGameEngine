//! 交付端只持有基包清单，接收端只持有基包和传输目录。全量打包用作逐字节对照。

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use xgc_store::{
    save_project, save_world, ProjectContent, ProjectManifest, SceneCatalog, PROJECT_FORMAT_VERSION,
};
use xgc_world::{Script, Transform, World};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "xgc-delta-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&dir).unwrap();
        let fixture = Self(dir);
        for subdir in ["source", "export", "receiver"] {
            fs::create_dir(fixture.0.join(subdir)).unwrap();
        }
        fixture
    }

    fn cli(&self, args: &[&str], code: i32) -> String {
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

    fn write(&self, file: &str, data: &[u8]) {
        fs::write(self.0.join("source").join(file), data).unwrap();
    }

    fn world(&self) {
        let mut world = World::new();
        world.spawn((
            Transform::default(),
            Script {
                paths: vec!["move.lua".into()],
            },
        ));
        save_world(&self.0.join("source/scene.json"), &world.world_data()).unwrap();
        self.write(
            "move.lua",
            b"function update(ctx) set_pos(ctx, 1, 0, 0) end",
        );
    }

    fn export_manifest(&self) {
        fs::copy(
            self.0.join("receiver/base/cook.json"),
            self.0.join("export/cook.json"),
        )
        .unwrap();
    }

    fn snapshot(&self, package: &str) -> BTreeMap<String, Vec<u8>> {
        let dir = self.0.join(package);
        let manifest = xgc_asset::verify_manifest(&dir).unwrap().unwrap();
        manifest
            .files
            .into_iter()
            .map(|file| file.path)
            .chain(std::iter::once("cook.json".into()))
            .map(|path| {
                let data = fs::read(dir.join(&path)).unwrap();
                (path, data)
            })
            .collect()
    }

    fn only_blob(&self, data: &[u8]) -> PathBuf {
        let dir = self.0.join("transfer");
        assert!(dir.join("delta.json").is_file());
        assert!(!dir.join("cook.json").exists());
        let blobs = dir.join("blobs");
        assert_eq!(fs::read_dir(&blobs).unwrap().count(), 1);
        let blob = blobs.join(blake3::hash(data).to_hex().as_str());
        assert_eq!(fs::read(&blob).unwrap(), data);
        blob
    }

    fn isolate_receiver(&self) {
        for dir in ["source", "export", "full"] {
            fs::remove_dir_all(self.0.join(dir)).unwrap();
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn cook_transfers_only_new_content_and_applies_without_source() {
    let f = Fixture::new();
    f.write("old.bin", b"reuse by hash");
    f.write("deleted.bin", b"old");
    f.cli(&["cook", "source", "receiver/base"], 0);
    f.export_manifest();
    let source = f.0.join("source");
    fs::rename(source.join("old.bin"), source.join("renamed.bin")).unwrap();
    fs::remove_file(source.join("deleted.bin")).unwrap();
    f.write("a.bin", b"new");
    f.write("b.bin", b"new");
    f.cli(&["cook", "source", "full"], 0);
    let expected = f.snapshot("full");
    let base = f.snapshot("receiver/base");
    let cook = [
        "cook",
        "source",
        "transfer",
        "--delta-from",
        "export/cook.json",
    ];
    f.cli(&cook, 0);
    let blob = f.only_blob(b"new");
    f.cli(&cook, 1);
    f.isolate_receiver();
    fs::write(&blob, b"bad").unwrap();
    let apply = ["apply-delta", "receiver/base", "transfer", "receiver/new"];
    f.cli(&apply, 1);
    assert!(!f.0.join("receiver/new").exists());
    fs::write(&blob, b"new").unwrap();
    f.cli(&apply, 0);
    assert_eq!(f.snapshot("receiver/base"), base);
    assert_eq!(f.snapshot("receiver/new"), expected);
}

#[test]
fn single_world_signature_is_checked_before_replacing_the_base() {
    let f = Fixture::new();
    f.world();
    f.cli(&["pack", "source/scene.json", "source", "receiver/base"], 0);
    f.export_manifest();
    let old = f.snapshot("receiver/base");
    let changed = b"function update(ctx) set_pos(ctx, 7, 0, 0) end";
    f.write("move.lua", changed);
    f.cli(
        &[
            "pack",
            "source/scene.json",
            "source",
            "transfer",
            "--delta-from",
            "export/cook.json",
        ],
        0,
    );
    f.only_blob(changed);
    f.cli(&["pack", "source/scene.json", "source", "full"], 0);
    let expected = f.snapshot("full");
    let played = f.cli(&["run-cooked", "full", "1"], 0);
    let key = f.cli(&["publisher-keygen", "offline.pk8"], 0);
    let public = key.strip_prefix("publisher=").unwrap();
    f.cli(
        &["sign-package", "receiver/base", "offline.pk8", "old.sig"],
        0,
    );
    f.cli(&["sign-package", "full", "offline.pk8", "new.sig"], 0);
    fs::remove_file(f.0.join("offline.pk8")).unwrap();
    // 旧包与新包来自同一发布者。验签对象必须是要发布的那一份清单。
    f.isolate_receiver();
    let apply = |sig, code| {
        f.cli(
            &[
                "apply-delta",
                "receiver/base",
                "transfer",
                "receiver/base",
                "--publisher",
                public,
                sig,
            ],
            code,
        )
    };
    apply("old.sig", 1);
    assert_eq!(f.snapshot("receiver/base"), old);
    apply("new.sig", 0);
    assert_eq!(f.snapshot("receiver/base"), expected);
    assert_eq!(
        f.cli(
            &[
                "run-cooked",
                "receiver/base",
                "1",
                "--publisher",
                public,
                "new.sig"
            ],
            0
        ),
        played
    );
}

#[test]
fn private_key_must_stay_outside_transfer_directory() {
    let f = Fixture::new();
    f.write("model.bin", b"mesh");
    f.cli(&["cook", "source", "receiver/base"], 0);
    f.cli(
        &[
            "cook",
            "source",
            "transfer",
            "--delta-from",
            "receiver/base/cook.json",
        ],
        0,
    );
    f.cli(&["publisher-keygen", "transfer/private.pk8"], 1);
    assert!(!f.0.join("transfer/private.pk8").exists());
}

#[test]
fn project_delta_can_change_just_runtime_settings() {
    let f = Fixture::new();
    f.world();
    let project = f.0.join("source/project.xgc");
    let mut manifest = ProjectManifest {
        format_version: PROJECT_FORMAT_VERSION,
        native_plugins: Vec::new(),
        next_entity_id: 100,
        name: "Delta".into(),
        scene_catalog: SceneCatalog::from_world_paths("scene.json", ["scene.json"]),
        content: ProjectContent {
            models: "Resources".into(),
            textures: "Resources".into(),
            audio: "Resources".into(),
            shaders: None,
            prefabs: "Prefabs".into(),
            scripts: "Scripts".into(),
        },
        layers: Default::default(),
        search_paths: Vec::new(),
        input: None,
        render: Default::default(),
        quality: Default::default(),
    };
    save_project(&project, &manifest).unwrap();
    f.cli(&["pack", "source", "receiver/base"], 0);
    f.export_manifest();
    manifest.render.exposure = 2.25;
    save_project(&project, &manifest).unwrap();
    f.cli(
        &[
            "pack",
            "source/project.xgc",
            "transfer",
            "--delta-from",
            "export/cook.json",
        ],
        0,
    );
    let blobs = f.0.join("transfer/blobs");
    assert!(!blobs.exists() || fs::read_dir(blobs).unwrap().count() == 0);
    f.cli(&["pack", "source", "full"], 0);
    let expected = f.snapshot("full");
    assert_ne!(expected, f.snapshot("receiver/base"));
    f.isolate_receiver();
    f.cli(
        &["apply-delta", "receiver/base", "transfer", "receiver/new"],
        0,
    );
    assert_eq!(f.snapshot("receiver/new"), expected);
}

#[test]
fn delta_options_never_fall_back_to_full_output() {
    let f = Fixture::new();
    for command in ["cook", "pack"] {
        for suffix in [
            vec!["--delta-from"],
            vec!["--unknown"],
            vec!["--delta-from", "a", "--delta-from", "b"],
            vec!["--delta-from", "--unknown"],
        ] {
            let mut args = vec![command, "source", "transfer"];
            args.extend(suffix);
            f.cli(&args, 2);
            assert!(!f.0.join("transfer").exists());
        }
    }
    f.cli(
        &["cook", "source", "transfer", "--delta-from", "missing"],
        1,
    );
    f.cli(&["apply-delta", "bad", "missing", "out", "--unknown"], 2);
    f.cli(
        &["apply-delta", "bad", "missing", "out", "--publisher", "hex"],
        2,
    );
    f.cli(
        &[
            "apply-delta",
            "bad",
            "missing",
            "out",
            "--publisher",
            "key",
            "sig",
            "--publisher",
            "other",
            "sig",
        ],
        2,
    );
    assert!(!f.0.join("out").exists());
}
