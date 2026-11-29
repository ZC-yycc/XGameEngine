//! 原生项目升级走真实命令行，源项目和所有未改写的文件逐字节核对。

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

use xgc_base::EntityId;
use xgc_store::{
    decode_prefab, load_project, load_world, save_prefab, save_world, PrefabDefinition,
};
use xgc_world::{Name, PrefabInstance, World, WorldData};

const TOP_PREFAB: &str = "Prefabs/top.prefab.json";
const NESTED_PREFAB: &str = "Extras/deep.prefab.json";

const MANIFEST: &str = r#"
// 测试带注释、选项与枚举的原生清单。
(
    format_version: 1,
    name: "Fixture",
    entry_scene: "scenes/main.json",
    scenes: ["scenes/main.json", "scenes/other.json"],
    content: (
        models: "Resources", textures: "Resources", audio: "Resources",
        prefabs: "Prefabs", scripts: "Scripts",
    ),
    search_paths: ["Fallback"],
    quality: (preset: Some(High)),
)
"#;

struct Temp(PathBuf);

impl Temp {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "xgc_upgrade_{}_{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed),
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn fixture(root: &Path) -> [(PathBuf, WorldData); 2] {
    fs::create_dir_all(root.join("Resources/empty")).unwrap();
    fs::write(root.join("project.xgc"), MANIFEST).unwrap();
    fs::write(root.join("Resources/data.bin"), [0, 255, 46]).unwrap();
    fs::write(root.join("notes.txt"), "保留项目里的任意普通文件\n").unwrap();

    let mut main = World::new();
    main.spawn((PrefabInstance {
        source: "guid://aabbccdd".into(),
        source_id: 2,
        root: true,
    },));
    save_world(&root.join("scenes/main.json"), &main.world_data()).unwrap();
    let mut other = World::new();
    other.reserve_entity_ids(1);
    other.spawn((Name {
        value: "other".into(),
    },));
    save_world(&root.join("scenes/other.json"), &other.world_data()).unwrap();

    let mut prefab = World::new();
    prefab.reserve_entity_ids(2);
    prefab.spawn((PrefabInstance {
        source: NESTED_PREFAB.into(),
        source_id: 70,
        root: true,
    },));
    // 只被另一个资产引用的预制体也被扫描，水位还要记住删除实体留过的 ID。
    let mut nested = World::new();
    nested.reserve_entity_ids(70);
    nested.spawn((Name {
        value: "nested".into(),
    },));
    nested.reserve_entity_ids(20);
    let worlds = [
        (PathBuf::from(TOP_PREFAB), prefab.world_data()),
        (PathBuf::from(NESTED_PREFAB), nested.world_data()),
    ];
    for (path, world) in &worlds {
        save_v6_prefab(&root.join(path), world);
    }
    fs::write(
        root.join("Prefabs/top.prefab.json.meta"),
        "(guid: \"aabbccdd\")",
    )
    .unwrap();
    worlds
}

fn save_v6_prefab(path: &Path, world: &WorldData) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let document = serde_json::json!({"format_version": 6, "kind": "prefab", "payload": world});
    fs::write(path, serde_json::to_vec_pretty(&document).unwrap()).unwrap();
}

fn assert_imported_flat(bytes: &[u8], world: WorldData) {
    let raw: serde_json::Value = serde_json::from_slice(bytes).unwrap();
    assert_eq!(raw["format_version"], 7);
    assert_eq!(
        decode_prefab(bytes).unwrap(),
        PrefabDefinition::Flat { world }
    );
}

fn set_current_manifest(root: &Path, watermark: u64) {
    let manifest = MANIFEST.replace(
        "format_version: 1,",
        &format!("format_version: 2,\n    next_entity_id: {watermark},"),
    );
    fs::write(root.join("project.xgc"), manifest).unwrap();
}

fn snapshot(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                dirs.push(entry.path());
            } else {
                let path = entry.path();
                files.insert(
                    path.strip_prefix(root).unwrap().into(),
                    fs::read(path).unwrap(),
                );
            }
        }
    }
    files
}

fn migrate(source: &Path, target: &Path, dry_run: bool) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_xgc"));
    cmd.arg("migrate").arg(source).arg(target);
    if dry_run {
        cmd.arg("--dry-run");
    }
    cmd.output().unwrap()
}

fn check(root: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_xgc"))
        .arg("check")
        .arg(root)
        .output()
        .unwrap()
}

fn status(output: &Output, expected: i32) {
    assert_eq!(
        output.status.code(),
        Some(expected),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}

#[test]
fn snapshot_commands_cannot_overwrite_a_registered_scene() {
    let temp = Temp::new();
    let old_project = temp.0.join("old");
    let project = temp.0.join("native");
    fixture(&old_project);
    status(&migrate(&old_project, &project, false), 0);
    let scene = project.join("scenes/main.json");
    let baseline = fs::read(&scene).unwrap();
    let old_scenes = temp.0.join("legacy-scenes");
    let old_scene = old_scenes.join("main.ron");
    fs::create_dir(&old_scenes).unwrap();
    fs::write(&old_scene, "(format_version: 2, entities: [])").unwrap();

    let export = |path: &Path| {
        Command::new(env!("CARGO_BIN_EXE_xgc"))
            .arg("export")
            .arg(path)
            .output()
            .unwrap()
    };
    let run = |path: &Path| {
        Command::new(env!("CARGO_BIN_EXE_xgc"))
            .arg("run-scripts")
            .arg(&scene)
            .arg(&project)
            .arg("1")
            .arg(path)
            .output()
            .unwrap()
    };
    for (output, code) in [
        (export(&scene), 1),
        (run(&scene), 2),
        (migrate(&old_scene, &scene, false), 1),
        (migrate(&old_scenes, scene.parent().unwrap(), false), 1),
    ] {
        status(&output, code);
        assert!(String::from_utf8_lossy(&output.stderr).contains("已登记场景"));
    }
    assert_eq!(fs::read(&scene).unwrap(), baseline);
    let detached = project.join("scenes/export.json");
    status(&export(&detached), 0);
    assert!(!load_world(&detached).unwrap().entities.is_empty());
    status(&run(&detached), 0);
    status(&migrate(&old_scene, &detached, false), 0);
    assert!(load_world(&detached).unwrap().entities.is_empty());
}

#[test]
fn upgrades_native_project_without_rewriting_worlds_or_guids() {
    let temp = Temp::new();
    let source = temp.0.join("source");
    let target = temp.0.join("new-parent/upgraded");
    let worlds = fixture(&source);
    let source_lock = if cfg!(windows) {
        ".XGC-PROJECT.LOCK"
    } else {
        ".xgc-project.lock"
    };
    fs::write(source.join(source_lock), "锁文件只属于源项目").unwrap();
    let before = snapshot(&source);

    let dry_run = migrate(&source, &target, true);
    status(&dry_run, 0);
    assert!(String::from_utf8_lossy(&dry_run.stdout).contains("next_entity_id=91"));
    assert!(!target.parent().unwrap().exists());
    assert_eq!(snapshot(&source), before);

    status(&migrate(&source, &target, false), 0);
    status(&check(&target), 0);
    let mut copied = snapshot(&target);
    let manifest = copied.remove(Path::new("project.xgc")).unwrap();
    assert_eq!(
        copied.remove(Path::new(".xgc-project.lock")),
        Some(Vec::new())
    );
    let manifest_text = String::from_utf8(manifest).unwrap();
    assert!(
        manifest_text.contains("format_version: 2"),
        "{manifest_text}"
    );
    assert!(
        manifest_text.contains("next_entity_id: 91"),
        "{manifest_text}"
    );
    let manifest = load_project(&target.join("project.xgc")).unwrap();
    assert_eq!(manifest.search_paths, ["Fallback"]);
    assert_eq!(
        manifest.quality.preset,
        Some(xgc_base::render_settings::QualityPreset::High)
    );
    assert!(target.join("Resources/empty").is_dir());

    let mut source_files = before.clone();
    source_files.remove(Path::new("project.xgc"));
    source_files.remove(Path::new(source_lock));
    for (path, world) in worlds {
        source_files.remove(&path).unwrap();
        assert_imported_flat(&copied.remove(&path).unwrap(), world);
    }
    assert_eq!(copied, source_files);
    assert_eq!(snapshot(&source), before);
    status(&check(&source), 1);

    // 升级输出已是当前格式，不能当 v1 再跑一次。
    let repeat = temp.0.join("repeat");
    status(&migrate(&target, &repeat, false), 2);
    assert!(!repeat.exists());
}

#[test]
fn upgrades_only_v6_prefabs_in_a_v2_project_and_preserves_current_assets() {
    let temp = Temp::new();
    let source = temp.0.join("source");
    let target = temp.0.join("new-parent/upgraded");
    let [(old_path, old_world), (current_path, current_world)] = fixture(&source);
    set_current_manifest(&source, 150);
    save_prefab(
        &source.join(current_path),
        &PrefabDefinition::Flat {
            world: current_world,
        },
    )
    .unwrap();
    let before = snapshot(&source);

    let native = check(&source);
    status(&native, 2);
    let text = String::from_utf8(native.stdout).unwrap();
    assert!(
        text.contains("[prefab.parse]") && text.contains("当前 7"),
        "{text}"
    );
    let dry_run = migrate(&source, &target, true);
    status(&dry_run, 0);
    assert!(String::from_utf8_lossy(&dry_run.stdout).contains("next_entity_id=150"));
    assert!(!target.parent().unwrap().exists());
    assert_eq!(snapshot(&source), before);

    status(&migrate(&source, &target, false), 0);
    status(&check(&target), 0);
    let mut copied = snapshot(&target);
    assert_imported_flat(&copied.remove(&old_path).unwrap(), old_world);
    let mut unchanged = before.clone();
    unchanged.remove(&old_path).unwrap();
    assert_eq!(copied, unchanged);
    assert_eq!(snapshot(&source), before);
}

#[test]
fn invalid_prefab_and_pending_apply_leave_projects_untouched() {
    let temp = Temp::new();
    let source = temp.0.join("source");
    let target = temp.0.join("new-parent/upgrade");
    let [(path, world), _] = fixture(&source);
    set_current_manifest(&source, 150);
    let path = source.join(path);
    let mut bad: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    bad["payload"]["base"] = serde_json::Value::String("guid://ffffffff".into());
    fs::write(&path, serde_json::to_vec(&bad).unwrap()).unwrap();
    let before = snapshot(&source);
    for dry_run in [true, false] {
        let rejected = migrate(&source, &target, dry_run);
        status(&rejected, 2);
        let error = String::from_utf8_lossy(&rejected.stderr);
        assert!(
            error.contains("[prefab.parse]") && error.contains("unknown field `base`"),
            "{error}"
        );
        assert!(!target.parent().unwrap().exists());
        assert_eq!(snapshot(&source), before);
    }

    save_v6_prefab(&path, &world);
    // 即使日志无法解析，离线入口也应原样交还给源项目的恢复逻辑。
    fs::write(source.join(".xgc-prefab-apply.pending"), "未完成的事务原文").unwrap();
    let before = snapshot(&source);
    for dry_run in [true, false] {
        let rejected = migrate(&source, &target, dry_run);
        status(&rejected, 2);
        assert!(String::from_utf8_lossy(&rejected.stderr).contains("有未完成的预制体 Apply"));
        assert!(!target.parent().unwrap().exists());
        assert_eq!(snapshot(&source), before);
    }
}

#[test]
fn check_reports_entity_ids_and_document_cursors_above_project_watermark() {
    let temp = Temp::new();
    let root = temp.0.join("project");
    for (path, world) in fixture(&root) {
        save_prefab(&root.join(path), &PrefabDefinition::Flat { world }).unwrap();
    }
    // 手写一个低于文件水位的清单，实体 ID 恰好等于项目上界。
    set_current_manifest(&root, 70);
    let before = snapshot(&root);

    let result = check(&root);
    status(&result, 2);
    let stdout = String::from_utf8(result.stdout).unwrap();
    let mut problems = stdout
        .lines()
        .filter(|line| line.contains("[project.id_watermark]"));
    assert_eq!(problems.clone().count(), 2, "{stdout}");
    assert!(problems.all(|line| line.contains("deep.prefab.json")));
    assert!(stdout.contains("文件 ID 水位 91 超出项目 next_entity_id 70"));
    assert!(stdout.contains("实体 ID 70 未低于项目 next_entity_id 70"));
    assert_eq!(snapshot(&root), before);
}

#[test]
fn rejects_duplicate_ids_and_unsafe_output_paths_without_writes() {
    let temp = Temp::new();
    let source = temp.0.join("source");
    fixture(&source);
    let before = snapshot(&source);
    let target = source.join("not-created").join("..").join("target");
    status(&migrate(&source, &target, false), 2);
    assert!(!source.join("not-created").exists());
    status(&migrate(&source, &temp.0, false), 2);
    let existing = temp.0.join("existing");
    fs::create_dir(&existing).unwrap();
    status(&migrate(&source, &existing, false), 2);
    assert_eq!(fs::read_dir(&existing).unwrap().count(), 0);
    assert_eq!(snapshot(&source), before);

    let other = source.join("scenes/other.json");
    let mut data = load_world(&other).unwrap();
    data.entities[0].id = EntityId::from_raw(0);
    save_world(&other, &data).unwrap();
    let before = snapshot(&source);
    let target = temp.0.join("out");
    for dry_run in [true, false] {
        let rejected = migrate(&source, &target, dry_run);
        status(&rejected, 2);
        assert!(String::from_utf8_lossy(&rejected.stderr).contains("[project.duplicate_id]"));
        assert!(!target.exists());
        assert_eq!(snapshot(&source), before);
    }
}
