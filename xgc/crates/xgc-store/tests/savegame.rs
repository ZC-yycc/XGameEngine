//! 存档落盘回归：槽名路径、确定性 RON、只读查询与坏文件拒绝。

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use xgc_store::{
    delete_save, list_saves, read_save, save_exists, save_slot_path, save_slot_relative,
    write_save, SaveError, SAVE_DIR,
};
use xgc_world::{EntityState, SaveGame, SaveValue};

struct TempRoot(PathBuf);

impl TempRoot {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "xgc_store_save_{tag}_{}_{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempRoot {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn profiles_are_lazy_and_refuse_relative_bases() {
    use xgc_store::{DataScope, UserData};
    let base = TempRoot::new("profiles");
    let id = "1234567890abcdef1234567890abcdef".parse().unwrap();
    let profile = UserData::at(base.path(), DataScope::Preview, &id);
    let root = profile.root().unwrap();
    assert!(list_saves(&root).is_empty());
    assert!(!save_exists(&root, "missing"));
    assert!(read_save(&root, "missing").is_err());
    assert!(!base.path().join("XGC").exists());
    assert!(UserData::at(Path::new("relative"), DataScope::Player, &id)
        .root()
        .is_err());
}

#[cfg(any(unix, windows))]
#[test]
fn slot_queries_reads_writes_and_deletion_reject_redirected_directory() {
    let base = TempRoot::new("redirect");
    let target = TempRoot::new("outside");
    let slot = target.path().join("outside.sav");
    fs::write(&slot, b"untouched").unwrap();
    let link = base.path().join(SAVE_DIR);
    #[cfg(unix)]
    std::os::unix::fs::symlink(target.path(), &link).unwrap();
    #[cfg(windows)]
    assert!(std::process::Command::new("powershell.exe")
        .args(["-NoProfile","-NonInteractive","-Command","$ErrorActionPreference='Stop'; New-Item -ItemType Junction -Path $env:XGC_TEST_LINK -Target $env:XGC_TEST_TARGET | Out-Null"])
        .env("XGC_TEST_LINK",&link).env("XGC_TEST_TARGET",target.path()).status().unwrap().success());
    assert!(list_saves(base.path()).is_empty());
    assert!(!save_exists(base.path(), "outside"));
    assert!(matches!(
        read_save(base.path(), "outside"),
        Err(SaveError::Io { .. })
    ));
    assert!(write_save(base.path(), "outside", &sample_save()).is_err());
    assert!(delete_save(base.path(), "outside").is_err());
    assert_eq!(fs::read(slot).unwrap(), b"untouched");
}

fn sample_save() -> SaveGame {
    let mut save = SaveGame::new();
    save.scene = "Scenes/Level.json".into();
    save.game_time = 12.5;
    save.vars.insert("chapter".into(), SaveValue::Number(2.0));
    save.entities.push(EntityState {
        id: 9,
        position: [3.0, 0.0, -1.0],
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale: [1.0; 3],
        linear_velocity: [0.0; 3],
        angular_velocity: [0.0; 3],
        vars: Default::default(),
    });
    save.entities.push(EntityState {
        id: 2,
        position: [0.0, 1.0, 0.0],
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale: [2.0, 2.0, 2.0],
        linear_velocity: [1.0, -2.0, 3.0],
        angular_velocity: [0.25, 0.0, -0.5],
        vars: [("hp".to_string(), SaveValue::Number(10.0))]
            .into_iter()
            .collect(),
    });
    save
}

#[test]
fn save_roundtrip_is_deterministic_and_lossless() {
    let root = TempRoot::new("roundtrip");
    let mut save = sample_save();
    // 未排序的输入必须经 write_save 的体检排序后再落盘。
    save.entities.swap(0, 1);

    let relative = write_save(root.path(), "slot1", &save).unwrap();
    assert_eq!(relative.relative, "Saves/slot1.sav");
    assert!(relative.times.replaced);
    let path = root.path().join(SAVE_DIR).join("slot1.sav");
    let first = fs::read(&path).unwrap();

    // 同状态第二次写盘逐字节不变；零速度字段不落盘（文本更干净）。
    let duplicate = write_save(root.path(), " slot1.sav ", &save).unwrap();
    assert!(!duplicate.times.replaced);
    assert_eq!(duplicate.times.bytes, first.len());
    assert_eq!(duplicate.times.sync_ns, 0);
    let second = fs::read(&path).unwrap();
    assert_eq!(first, second);
    let text = String::from_utf8(first).unwrap();
    assert!(text.contains("format_version: 3"), "{text}");
    assert!(text.contains("origin:"), "{text}");
    assert_eq!(text.matches("angular_velocity").count(), 1, "{text}");

    let loaded = read_save(root.path(), "slot1").unwrap();
    let mut expected = save.clone();
    expected.validated().unwrap();
    assert_eq!(loaded, expected);
    assert_eq!(loaded.entities[0].id, 2);
    assert_eq!(loaded.entities[1].id, 9);
    assert_eq!(loaded.vars.get("chapter"), Some(&SaveValue::Number(2.0)));
    assert_eq!(loaded.scene, "Scenes/Level.json");

    // 同槽后缀、子目录与路径分隔符归一。
    assert_eq!(
        save_slot_relative("chapter1/slot2/").unwrap(),
        "Saves/chapter1/slot2.sav"
    );
    assert_eq!(
        save_slot_relative("chapter1\\slot2.sav").unwrap(),
        "Saves/chapter1/slot2.sav"
    );
    write_save(root.path(), "chapter1/slot2", &save).unwrap();
    assert_eq!(
        read_save(root.path(), "chapter1/slot2.sav").unwrap(),
        expected
    );
    assert!(root.path().join("Saves/chapter1/slot2.sav").is_file());
}

#[test]
fn invalid_slots_and_bad_files_are_rejected_without_side_effects() {
    let root = TempRoot::new("invalid");
    let save = sample_save();
    for bad in ["", "   ", "/", "\\", "../escape", "a:b", "CON", "bad?"] {
        let err = write_save(root.path(), bad, &save).unwrap_err();
        assert!(
            matches!(err, SaveError::InvalidSlot { .. }),
            "{bad:?}: {err}"
        );
        assert!(err.to_string().contains("不能当文件名用"));
    }
    assert!(!root.path().join(SAVE_DIR).exists());

    // 内容不合法在碰盘前就拒绝，不创建目录或文件。
    let mut bad_version = save.clone();
    bad_version.format_version = 9;
    let err = write_save(root.path(), "v9", &bad_version).unwrap_err();
    assert!(matches!(err, SaveError::Invalid { .. }));
    assert!(!root.path().join(SAVE_DIR).exists());

    // 读不存在的槽只报 IO，不创建目录。
    let missing = read_save(root.path(), "missing").unwrap_err();
    assert!(matches!(missing, SaveError::Io { .. }));
    assert!(missing.to_string().contains("存档读写失败"));
    assert!(!root.path().join(SAVE_DIR).exists());

    // 坏 RON / 版本不符 / 非单位旋转分别给出解析与体检错误。
    let dir = root.path().join(SAVE_DIR);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("corrupt.sav"), "not ron {").unwrap();
    let err = read_save(root.path(), "corrupt").unwrap_err();
    assert!(matches!(err, SaveError::Parse { .. }), "{err}");
    assert!(err.to_string().contains("存档解析失败"));

    for raw in [
        "(format_version:3,origin:(x:0,z:0),scene:\"\",entities:[])",
        "(format_version:3,cells:(catalog:\"\",resident:[],removed:[],changed:[]),scene:\"\",entities:[])",
    ] {
        fs::write(dir.join("absent.sav"),raw).unwrap();
        assert!(matches!(
            read_save(root.path(), "absent"),
            Err(SaveError::Parse { .. })
        ));
    }
    let mut wrong = save.clone();
    wrong.format_version = 2;
    fs::write(dir.join("wrong.sav"), ron::to_string(&wrong).unwrap()).unwrap();
    let err = read_save(root.path(), "wrong").unwrap_err();
    assert!(matches!(err, SaveError::Invalid { .. }), "{err}");

    let mut bad_rotation = save.clone();
    bad_rotation.entities[0].rotation = [0.0, 0.0, 0.0, 3.0];
    fs::write(
        dir.join("rotation.sav"),
        ron::ser::to_string_pretty(&bad_rotation, ron::ser::PrettyConfig::default()).unwrap(),
    )
    .unwrap();
    let err = read_save(root.path(), "rotation").unwrap_err();
    assert!(matches!(err, SaveError::Invalid { .. }), "{err}");
    assert!(err.to_string().contains("not unit"));
}

#[test]
fn list_exists_and_delete_only_see_direct_save_files() {
    let root = TempRoot::new("list");
    let save = sample_save();
    assert!(!save_exists(root.path(), "alpha"));
    assert_eq!(list_saves(root.path()), Vec::<String>::new());

    write_save(root.path(), "beta", &save).unwrap();
    write_save(root.path(), "alpha.sav", &save).unwrap();
    write_save(root.path(), "nested/gamma", &save).unwrap();
    fs::write(root.path().join(SAVE_DIR).join("readme.txt"), "x").unwrap();
    assert!(save_exists(root.path(), "alpha"));
    assert!(save_exists(root.path(), "nested/gamma"));
    assert!(!save_exists(root.path(), "nested"));
    // 列表只收 Saves/ 直接子项里的 .sav，隐藏子目录的槽。
    assert_eq!(
        list_saves(root.path()),
        vec!["alpha".to_string(), "beta".to_string()]
    );

    let path = save_slot_path(root.path(), "alpha").unwrap();
    assert_eq!(path, root.path().join("Saves/alpha.sav"));
    assert!(delete_save(root.path(), "alpha").unwrap());
    assert!(!delete_save(root.path(), "alpha").unwrap());
    assert!(!save_exists(root.path(), "alpha"));
    assert_eq!(list_saves(root.path()), vec!["beta".to_string()]);

    // 子目录槽可单独删除，不影响直接子项列表。
    assert!(delete_save(root.path(), "nested/gamma.sav").unwrap());
    assert!(!root.path().join("Saves/nested/gamma.sav").exists());
}

#[cfg(windows)]
#[test]
fn locked_target_fails_and_leaves_old_save_intact() {
    use std::os::windows::fs::OpenOptionsExt;

    let root = TempRoot::new("locked");
    let save = sample_save();
    write_save(root.path(), "slot1", &save).unwrap();
    let path = root.path().join("Saves/slot1.sav");
    let before = fs::read(&path).unwrap();

    // 分享模式 0 在 Windows 上挡住替换，模拟另一个进程正占用存档。
    let handle = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&path)
        .unwrap();
    let mut changed = save.clone();
    changed.scene = "Scenes/Other.json".into();
    let err = write_save(root.path(), "slot1", &changed).unwrap_err();
    drop(handle);
    assert!(matches!(err, SaveError::Io { .. }), "{err}");
    assert_eq!(fs::read(&path).unwrap(), before, "失败不能截断原存档");

    // 临时文件必须清干净，失败后下一次保存能正常覆盖。
    let leftovers: Vec<_> = fs::read_dir(root.path().join(SAVE_DIR))
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name != "slot1.sav")
        .collect();
    assert!(leftovers.is_empty(), "遗留暂存文件：{leftovers:?}");
    write_save(root.path(), "slot1", &changed).unwrap();
    assert_eq!(read_save(root.path(), "slot1").unwrap(), {
        let mut expected = changed;
        expected.validated().unwrap();
        expected
    });
}
