//! 捕获计划后直接改写源文件，不靠并发时序碰撞发布窗口。

use std::fs;
use std::path::PathBuf;

use xgc_store::{save_world, ProjectSession};
use xgc_world::WorldData;

use super::{
    check_upgrade_source, project_entries, publish, world_imports, UpgradeError, UpgradePlan,
    MANIFEST,
};

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn publish_refuses_a_registered_world_changed_after_capture() {
    let path = std::env::temp_dir().join(format!("xgc-upgrade-source-cas-{}", std::process::id(),));
    fs::create_dir(&path).unwrap();
    let temp = TempDir(path);
    let root = temp.0.join("source");
    let output = temp.0.join("published");
    let staging = temp.0.join(".published.xgc-upgrade-staging");
    fs::create_dir(&root).unwrap();
    let root = root.canonicalize().unwrap();
    let world_path = root.join("scenes/main.json");
    save_world(&world_path, &WorldData::default()).unwrap();
    let original_manifest = br#"(
        format_version: 4,
        next_entity_id: 1,
        name: "CAS",
        scene_catalog: (
            entry_scene: "scenes/main.json",
            build_order: [],
            files: [(scene: "scenes/main.json", world: "scenes/main.json")],
        ),
        content: (
            models: "Models", textures: "Textures", audio: "Audio",
            prefabs: "Prefabs", scripts: "Scripts",
        ),
    )"#;
    fs::write(root.join(MANIFEST), original_manifest).unwrap();
    let project = ProjectSession::open(&root).unwrap();
    let plan = UpgradePlan {
        entries: project_entries(&root).unwrap(),
        worlds: world_imports(&root, &project, None).unwrap(),
        prefabs: Default::default(),
        metas: Default::default(),
        manifest: None,
        original_manifest,
        source_project: &project,
        bundle: None,
    };
    check_upgrade_source(&root, &plan).unwrap();

    // 新原文仍合法，只有比较所捕获的世界字节才能拒绝发布。
    let updated = WorldData {
        revision: 1,
        ..WorldData::default()
    };
    save_world(&world_path, &updated).unwrap();
    let error = publish(&root, &output, &plan).unwrap_err();
    assert!(
        matches!(error, UpgradeError::Invalid(ref text) if text.contains("源文件在升级期间发生变更") && text.contains("main.json")),
        "{error:?}"
    );
    assert!(!output.exists());
    assert!(!staging.exists());
    assert_eq!(xgc_store::load_world(&world_path).unwrap(), updated);
}
