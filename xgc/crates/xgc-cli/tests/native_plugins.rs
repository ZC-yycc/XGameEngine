//! 原生插件体检与打包门禁的进程回归，不执行插件代码。
#![cfg(windows)]

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use xgc_base::{diagnostics::WORLD_UNKNOWN_COMPONENT, sha256, EntityId};
use xgc_reflect::{ComponentId, Value};
use xgc_store::{load_prefab, load_project, load_world, save_prefab, save_world, PrefabDefinition};
use xgc_world::{ComponentData, EntityData, Name, PrefabFieldOverride, WorldData};

const MANIFEST: &str = "project.xgc";
const METADATA: &str = "Plugins/check-fixture.json";
const LIBRARY: &str = "Plugins/check-fixture.dll";
const SCENE: &str = "scenes/main.json";
const PREFAB: &str = "Prefabs/gain.prefab.json";
const VARIANT: &str = "Prefabs/boost.prefab.json";
const BASE_GUID: &str = "e1f20000000000000000000000000000";
const VARIANT_GUID: &str = "e1f30000000000000000000000000000";
const GAIN: ComponentId = ComponentId(0x8f00_0101);
const PROJECT_NEXT_ID: u64 = 1_000;
const SCENE_ID: u64 = 41;
const PREFAB_ID: u64 = 81;

#[test]
fn check_accepts_declared_fields_without_loading_the_dll_byte_sentinel() {
    let project = Fixture::new("declared");
    for (prefab, guid) in [(PREFAB, BASE_GUID), (VARIANT, VARIANT_GUID)] {
        fs::write(
            project.0.join(format!("{prefab}.meta")),
            format!("(guid: {guid:?})"),
        )
        .unwrap();
    }
    // 变体覆盖也需要真实的项目字段定义，不能只在场景体检时替换目录。
    save_prefab(
        &project.0.join(VARIANT),
        &PrefabDefinition::Variant {
            base: format!("guid://{BASE_GUID}"),
            overrides: vec![PrefabFieldOverride {
                source_id: EntityId::from_raw(PREFAB_ID),
                component: GAIN,
                field_path: "gain".into(),
                value: Value::F64(0.875),
            }],
        },
    )
    .unwrap();

    let directory = project.check(&project.0, 0);
    let manifest = project.check(&project.0.join(MANIFEST), 0);
    assert_eq!(directory.stdout, manifest.stdout);
    assert!(directory.stderr.is_empty() && manifest.stderr.is_empty());
    let report = String::from_utf8(directory.stdout).unwrap();
    assert!(
        report.contains("scenes=1 entities=1 prefabs=2 scripts=0 assets=2 problems=0"),
        "{report}"
    );
    assert_eq!(
        load_project(&project.0.join(MANIFEST))
            .unwrap()
            .next_entity_id,
        PROJECT_NEXT_ID
    );
    assert_eq!(
        load_world(&project.0.join(SCENE)).unwrap().next_id,
        SCENE_ID + 1
    );
    let prefab = load_prefab(&project.0.join(PREFAB))
        .unwrap()
        .into_flat()
        .unwrap();
    assert_eq!(prefab.next_id, PREFAB_ID + 1);
}

#[test]
fn check_rejects_changed_metadata_or_library_as_manifest_errors() {
    let project = Fixture::new("changed");
    for (file, field) in [(METADATA, "metadata_sha256"), (LIBRARY, "library_sha256")] {
        let path = project.0.join(file);
        let original = fs::read(&path).unwrap();
        let mut changed = original.clone();
        // 保持元数据合法且数值未变，证明校验针对文件原文。
        changed.push(b' ');
        fs::write(&path, changed).unwrap();
        project.assert_manifest_error(&[&format!("native_plugins.{field}"), file, "SHA-256"]);
        fs::write(path, original).unwrap();
    }
}

#[test]
fn check_keeps_bad_plugin_declarations_in_the_manifest_error_category() {
    let project = Fixture::new("malformed");
    let path = project.0.join(MANIFEST);
    let manifest = fs::read_to_string(&path).unwrap();
    let digest = sha256_hex(&fs::read(project.0.join(METADATA)).unwrap());

    fs::write(&path, manifest.replace(METADATA, "../outside.json")).unwrap();
    project.assert_manifest_error(&["native_plugins", "../outside.json"]);
    fs::write(&path, manifest.replace(&digest, "invalid")).unwrap();
    project.assert_manifest_error(&["native_plugins.metadata_sha256"]);

    // 用正确摘要包住坏描述，确保触发的是描述解析而非摘要分支。
    let invalid = b"not a JSON document";
    fs::write(project.0.join(METADATA), invalid).unwrap();
    fs::write(&path, manifest.replace(&digest, &sha256_hex(invalid))).unwrap();
    project.assert_manifest_error(&["native_plugins", METADATA]);
}

#[test]
fn check_reports_undeclared_components_in_scene_and_prefab() {
    let project = Fixture::new("undeclared");
    // 文件仍在 Plugins/ 中，只有清单声明能让组件进入目录。
    project.write_manifest("");
    let output = project.check(&project.0, 2);
    assert!(output.stderr.is_empty());
    let report = String::from_utf8(output.stdout).unwrap();
    let code = format!("[{WORLD_UNKNOWN_COMPONENT}]");
    for document in [SCENE, "gain.prefab.json"] {
        assert!(
            report
                .lines()
                .any(|line| line.contains(document) && line.contains(&code)),
            "{report}"
        );
    }
    assert!(report.contains("problems=2"), "{report}");
}

#[test]
fn cook_and_both_pack_forms_refuse_plugins_without_replacing_published_output() {
    let project = Fixture::new("publish");
    let root = project.0.as_path();
    let scene = root.join(SCENE);
    let workspace = project.workspace();
    let assets = workspace.join("assets");
    let playable = workspace.join("playable");
    let commands: [(&str, &[&Path]); 3] = [
        ("cook", &[root, &assets]),
        ("pack", &[root, &playable]),
        ("pack", &[&scene, root, &playable]),
    ];

    let manifest = root.join(MANIFEST);
    let with_plugins = fs::read(&manifest).unwrap();
    project.write_manifest("");
    let name = ComponentData::from_component(&Name {
        value: "保留".into(),
    });
    project.save_documents(world(SCENE_ID, name.clone()), world(PREFAB_ID, name));
    for (command, paths) in commands {
        run_cli(command, paths, 0);
    }
    assert!(assets.join("cook.json").is_file() && playable.join("cook.json").is_file());

    // 只更改清单声明，排除普通体检或组包输入损坏导致的拒绝。
    fs::write(manifest, with_plugins).unwrap();
    project.check(root, 0);
    let before = snapshot(workspace);
    for (command, paths) in commands {
        let output = run_cli(command, paths, 2);
        assert!(output.stdout.is_empty());
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(
            error.contains("native_plugins"),
            "{command} {paths:?}：{error}"
        );
        assert_eq!(
            snapshot(workspace),
            before,
            "{command} {paths:?} 改变了项目或已发布产物"
        );
    }
}

struct Fixture(PathBuf);

impl Fixture {
    fn new(label: &str) -> Self {
        let workspace =
            std::env::temp_dir().join(format!("xgc-check-plugin-{}-{label}", std::process::id()));
        fs::create_dir(&workspace).unwrap();
        let project = Self(workspace.join("project"));
        fs::create_dir(&project.0).unwrap();
        for directory in ["Plugins", "scenes", "Prefabs"] {
            fs::create_dir(project.0.join(directory)).unwrap();
        }
        let metadata = serde_json::to_vec(&serde_json::json!({
            "format_version": 1,
            "plugin_id": "check-fixture",
            "components": [{
                "id": GAIN.0,
                "name": "fixture.gain",
                "summary": "进程体检的自定义组件",
                "fields": [{"name": "gain", "default": 0.5, "range": [0.0, 1.0], "doc": "增益"}],
                "behavior": {"callback_id": 1, "state_len": 0, "hooks": {"update": {"reads": [], "writes": []}}}
            }]
        }))
        .unwrap();
        // 文件名满足库声明，内容不是 PE。若 check 尝试加载而非只验摘要，进程不能正常通过。
        let sentinel = b"XGC check sentinel: these bytes are not a DLL\n";
        fs::write(project.0.join(METADATA), &metadata).unwrap();
        fs::write(project.0.join(LIBRARY), sentinel).unwrap();
        let metadata_sha256 = sha256_hex(&metadata);
        let library_sha256 = sha256_hex(sentinel);
        project.write_manifest(&format!(
            r#"(metadata: "{METADATA}", library: "{LIBRARY}", metadata_sha256: "{metadata_sha256}", library_sha256: "{library_sha256}")"#
        ));
        project.save_documents(gain_world(SCENE_ID, 0.75), gain_world(PREFAB_ID, 0.25));
        project
    }

    fn workspace(&self) -> &Path {
        self.0.parent().unwrap()
    }

    fn write_manifest(&self, plugins: &str) {
        // 冻结 v4 磁盘夹具，不依赖新增 Rust 类型，同一用例能在旧版本复跑并触发失败。
        let manifest = format!(
            r#"(
    format_version: 4,
    next_entity_id: {PROJECT_NEXT_ID},
    name: "CheckPlugins",
    scene_catalog: (entry_scene: "{SCENE}", build_order: [], files: [(scene: "{SCENE}", world: "{SCENE}")]),
    content: (models: "Resources", textures: "Resources", audio: "Resources", prefabs: "Prefabs", scripts: "Scripts"),
    native_plugins: [{plugins}],
)"#
        );
        fs::write(self.0.join(MANIFEST), manifest).unwrap();
    }

    fn save_documents(&self, scene: WorldData, prefab: WorldData) {
        save_world(&self.0.join(SCENE), &scene).unwrap();
        save_prefab(
            &self.0.join(PREFAB),
            &PrefabDefinition::Flat { world: prefab },
        )
        .unwrap();
    }

    fn check(&self, path: &Path, code: i32) -> Output {
        let before = snapshot(&self.0);
        let output = run_cli("check", &[path], code);
        assert_eq!(snapshot(&self.0), before, "check 改变了项目目录或文件原文");
        output
    }

    fn assert_manifest_error(&self, expected: &[&str]) {
        let output = self.check(&self.0, 1);
        assert!(output.stdout.is_empty());
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(
            error.starts_with("项目检查失败：") && error.contains("格式错误："),
            "{error}"
        );
        for part in expected {
            assert!(error.contains(*part), "缺少诊断 {part}：{error}");
        }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(self.workspace());
    }
}

fn run_cli(command: &str, paths: &[&Path], code: i32) -> Output {
    let output = Command::new(env!("CARGO_BIN_EXE_xgc"))
        .arg(command)
        .args(paths)
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(code),
        "{command} {paths:?}\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn gain_world(id: u64, gain: f64) -> WorldData {
    world(
        id,
        ComponentData {
            component: GAIN,
            fields: vec![("gain".into(), Value::F64(gain))],
        },
    )
}

fn world(id: u64, component: ComponentData) -> WorldData {
    let mut entity = EntityData::new(EntityId::from_raw(id));
    entity.components.push(component);
    WorldData {
        next_id: id + 1,
        entities: vec![entity],
        ..WorldData::default()
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hex = String::with_capacity(64);
    for byte in sha256(bytes).unwrap() {
        write!(hex, "{byte:02x}").unwrap();
    }
    hex
}

fn snapshot(root: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut entries = BTreeMap::new();
    let mut directories = vec![root.to_path_buf()];
    while let Some(dir) = directories.pop() {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let bytes = if entry.file_type().unwrap().is_dir() {
                directories.push(path.clone());
                None
            } else {
                Some(fs::read(&path).unwrap())
            };
            entries.insert(path, bytes);
        }
    }
    entries
}
