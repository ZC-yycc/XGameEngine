//! 原生插件体检、离线打包与授权门禁的进程回归，不执行插件代码。
#![cfg(windows)]

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use xgc_asset::{verify_manifest, CookContent, CookManifest};
use xgc_base::{diagnostics::WORLD_UNKNOWN_COMPONENT, sha256, EntityId};
use xgc_host::CookedSession;
use xgc_reflect::{ComponentId, Value};
use xgc_store::{
    audit_native_plugin_files, load_prefab, load_project, load_world, resolve_prefab, save_prefab,
    save_world, PrefabDefinition,
};
use xgc_world::{ComponentData, EntityData, Name, PrefabFieldOverride, PrefabInstance, WorldData};

const MANIFEST: &str = "project.xgc";
const COOK_MANIFEST: &str = "cook.json";
const TRUST: &str = "--trust-native-plugin";
const LOADER_ERROR: &str = "装载原生插件失败";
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
    project.write_gain_variant();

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
fn cook_and_single_world_pack_refuse_plugins_without_replacing_published_output() {
    let project = Fixture::new("publish");
    let root = project.0.as_path();
    let scene = root.join(SCENE);
    let workspace = project.workspace();
    let assets = workspace.join("assets");
    let playable = workspace.join("playable");
    let commands: [(&str, &[&Path]); 2] = [
        ("cook", &[root, &assets]),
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
    assert!(assets.join(COOK_MANIFEST).is_file() && playable.join(COOK_MANIFEST).is_file());
    let native = project.pack("native-no-plugins");
    // 用冻结的 XGCB v9 单实体原文和固定游戏身份独立复算第 5 版清单。
    let packed_manifest = fs::read(native.join(COOK_MANIFEST)).unwrap();
    let packed_world = fs::read(native.join("Worlds/scenes/main.xgcb")).unwrap();
    assert_eq!(
        sha256_hex(&packed_manifest),
        "c26c532fab556826f9b3ad6db0f3fd29ecc5974423082b989b9186588661ba6c"
    );
    assert_eq!(
        sha256_hex(&packed_world),
        "2f96ef3091d4cbf825878b6eceaba7d66db1ce48a63177476bc194aefe060a8e"
    );
    assert_eq!(snapshot(&native), snapshot(&playable));

    // 只更改清单声明，排除普通体检或组包输入损坏导致的拒绝。
    fs::write(manifest, with_plugins).unwrap();
    project.check(root, 0);
    let before = snapshot(workspace);
    for (command, paths) in commands {
        assert_error(run_cli(command, paths, 2), &["native_plugins"]);
        assert_eq!(
            snapshot(workspace),
            before,
            "{command} {paths:?} 改变了项目或已发布产物"
        );
    }
}

#[test]
fn pack_native_project_keeps_declared_bytes_and_resolves_referenced_variant_without_loading() {
    let project = Fixture::new("pack-declared");
    project.write_gain_variant();
    let mut scene = load_world(&project.0.join(SCENE)).unwrap();
    let variant_ref = format!("guid://{VARIANT_GUID}");
    // 只有场景真正引用变体，才能迫使 pack 用项目字段目录解析基资产和覆盖。
    scene.entities[0]
        .components
        .push(ComponentData::from_component(&PrefabInstance {
            source: variant_ref.clone(),
            source_id: PREFAB_ID,
            root: true,
        }));
    save_world(&project.0.join(SCENE), &scene).unwrap();

    let packed = project.pack("pack-dir");
    let from_manifest = project.workspace().join("pack-manifest");
    run_cli("pack", &[&project.0.join(MANIFEST), &from_manifest], 0);
    assert_eq!(snapshot(&packed), snapshot(&from_manifest));

    let declarations = load_project(&project.0.join(MANIFEST))
        .unwrap()
        .native_plugins;
    assert_eq!(declarations.len(), 1);
    let json: serde_json::Value =
        serde_json::from_slice(&fs::read(packed.join(COOK_MANIFEST)).unwrap()).unwrap();
    assert_eq!(json["version"], 5);
    assert_eq!(json["content"]["kind"], "playable");
    assert_eq!(
        json["content"]["native_plugins"],
        serde_json::to_value(&declarations).unwrap()
    );

    let packed = packed.canonicalize().unwrap();
    let manifest = verify_manifest(&packed).unwrap().unwrap();
    for relative in [LIBRARY, METADATA, PREFAB, VARIANT] {
        assert_eq!(
            manifest.read_verified_file(&packed, relative).unwrap(),
            fs::read(project.0.join(relative)).unwrap(),
            "包里必须登记并保留 {relative} 的原文"
        );
    }

    // 仅从包内描述建目录，证明读出的世界和变体能还原项目字段，而非只把未知列抄进包。
    let (session, _) = CookedSession::open(&packed, Some(SCENE), None).unwrap();
    assert_eq!(session.entry_data().unwrap(), scene);
    let world = session.restore_world().unwrap();
    assert_eq!(
        world.get_field(EntityId::from_raw(SCENE_ID), GAIN, "gain"),
        Some(Value::F64(0.75))
    );

    let (components, _plugins) = audit_native_plugin_files(&packed, &declarations).unwrap();
    let assets = xgc_asset::scan(&packed).unwrap();
    let variant = resolve_prefab(
        &packed,
        assets.resolve_unique(&variant_ref).unwrap(),
        components.registry(),
        |reference| assets.resolve_unique(reference).map(Path::to_path_buf),
        |path| assets.unique_reference_for_path(path),
        |path| Ok(fs::read(path)?),
    )
    .unwrap();
    let mut world = components.create_world();
    world.restore_world_data(&variant.world).unwrap();
    assert_eq!(
        world.get_field(EntityId::from_raw(PREFAB_ID), GAIN, "gain"),
        Some(Value::F64(0.875))
    );
}

#[test]
fn run_cooked_requires_exact_plugin_authorization_before_loading() {
    let project = Fixture::new("cooked-trust");
    let packed = project.pack("packed");
    let [library, metadata] = [LIBRARY, METADATA].map(|path| project.digest(path));
    let exact = format!("{library}:{metadata}");
    let wrong_library = format!("{}:{metadata}", "0".repeat(64));
    let wrong_metadata = format!("{library}:{}", "0".repeat(64));
    let rejected: [(&[&str], &[&str]); 5] = [
        (&[], &["缺少授权"]),
        (&[&wrong_library], &["缺少授权", "多余授权"]),
        (&[&wrong_metadata], &["缺少授权", "多余授权"]),
        (&[&exact, &exact], &["授权重复"]),
        (&[&exact, &wrong_metadata], &["多余授权"]),
    ];
    // 一个摘要相同并不等于授权了这对文件，正确授权也不能盖掉重复或多余项。
    for (grants, expected) in rejected {
        let mut args = vec!["0", "--scene", SCENE];
        for grant in grants {
            args.extend([TRUST, *grant]);
        }
        assert_cooked_error(&packed, &args, 1, expected);
    }
    assert_cooked_error(&packed, &[TRUST], 2, &[TRUST]);
    assert_cooked_error(&packed, &[TRUST, "not-a-pair"], 2, &["授权"]);

    // 验证发布者不能代替启动者给原生代码的授权。
    let key = project.workspace().join("private.pk8");
    let sig = project.workspace().join("release.sig");
    run_cli("publisher-keygen", &[&key], 0);
    let output = run_cli("sign-package", &[&packed, &key, &sig], 0);
    let public = String::from_utf8(output.stdout).unwrap();
    let public = public.trim().strip_prefix("publisher=").unwrap();
    let args = ["--publisher", public, sig.to_str().unwrap()];
    assert_cooked_error(&packed, &args, 1, &["缺少授权"]);
    // 同一非 PE 文件仅在授权完全匹配时才会抵达系统加载器。
    let args = ["0", "--scene", SCENE, TRUST, &exact];
    assert_cooked_error(&packed, &args, 1, &[LOADER_ERROR]);
}

#[test]
fn run_cooked_rejects_modified_plugin_bytes_even_with_recomputed_file_index() {
    let project = Fixture::new("cooked-tampering");
    let packed = project.pack("packed");
    let exact = project.grant();
    let args = [TRUST, &exact];
    let manifest_path = packed.join(COOK_MANIFEST);
    let original_manifest = fs::read(&manifest_path).unwrap();
    for (file, digest_field) in [(LIBRARY, "library_sha256"), (METADATA, "metadata_sha256")] {
        let path = packed.join(file);
        let original = fs::read(&path).unwrap();
        let mut changed = original.clone();
        // 描述仍是同一个合法 JSON，只改原始字节，避免误测成解析错误。
        changed.push(b' ');
        fs::write(&path, &changed).unwrap();
        assert_cooked_error(&packed, &args, 1, &["文件内容变化", file]);

        // 故意让普通完整性索引通过，才测得出 Store 的 SHA-256 是独立门禁。
        let mut manifest: CookManifest = serde_json::from_slice(&original_manifest).unwrap();
        let index = manifest
            .files
            .iter()
            .position(|entry| entry.path == file)
            .unwrap();
        manifest.files[index].size = changed.len() as u64;
        manifest.files[index].hash = blake3::hash(&changed).to_hex().to_string();
        write_reindexed_manifest(&manifest_path, &mut manifest);
        verify_manifest(&packed).unwrap().unwrap();
        assert_cooked_error(&packed, &args, 1, &[digest_field, "SHA-256", file]);

        // 连声明都跟着更新后，旧授权也不能用于不同的原文。
        let CookContent::Playable { native_plugins, .. } = &mut manifest.content else {
            panic!("夹具应为可运行的包");
        };
        if file == LIBRARY {
            native_plugins[0].library_sha256 = sha256_hex(&changed);
        } else {
            native_plugins[0].metadata_sha256 = sha256_hex(&changed);
        }
        write_reindexed_manifest(&manifest_path, &mut manifest);
        assert_cooked_error(&packed, &args, 1, &["缺少授权", "多余授权"]);

        fs::write(path, original).unwrap();
        fs::write(&manifest_path, &original_manifest).unwrap();
    }
}

#[test]
fn failed_native_repack_preserves_a_package_independent_from_changed_sources() {
    let project = Fixture::new("repack-changed");
    let packed = project.pack("packed");
    let before = snapshot(&packed);
    let exact = project.grant();

    for file in [LIBRARY, METADATA, MANIFEST] {
        let path = project.0.join(file);
        let original = fs::read(&path).unwrap();
        let changed = if file == MANIFEST {
            // 用合法但不匹配的摘要修改声明，不把测试降级为语法错误。
            String::from_utf8(original.clone())
                .unwrap()
                .replace(&project.digest(METADATA), &"0".repeat(64))
                .into_bytes()
        } else {
            let mut bytes = original.clone();
            bytes.push(b' ');
            bytes
        };
        fs::write(&path, changed).unwrap();
        let output = xgc("pack").args([&project.0, &packed]).output().unwrap();
        let artifact = if file == MANIFEST { METADATA } else { file };
        assert_error(output, &["native_plugins", "SHA-256", artifact]);
        assert_eq!(
            snapshot(&packed),
            before,
            "源 {file} 损坏后旧包必须逐字节保留"
        );
        verify_manifest(&packed).unwrap().unwrap();
        // 源文件尚未还原。旧包仍应独立完成校验与授权，直达非 PE 探针的加载错误。
        assert_cooked_error(&packed, &[TRUST, &exact], 1, &[LOADER_ERROR]);
        fs::write(path, original).unwrap();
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
        // 直接提供当前磁盘格式，独立检查插件声明的拒载路径。
        let manifest = format!(
            r#"(
    format_version: 5, game_id: "ab1234567890abcdeffedcba09876543",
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
        let asset = PrefabDefinition::Flat { world: prefab };
        save_prefab(&self.0.join(PREFAB), &asset).unwrap();
    }

    fn write_gain_variant(&self) {
        for (prefab, guid) in [(PREFAB, BASE_GUID), (VARIANT, VARIANT_GUID)] {
            fs::write(
                self.0.join(format!("{prefab}.meta")),
                format!("(guid: {guid:?})"),
            )
            .unwrap();
        }
        // 覆盖的是项目字段，误用仅内建的目录会在解析变体时失败。
        save_prefab(
            &self.0.join(VARIANT),
            &PrefabDefinition::Variant {
                structure: vec![],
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
    }

    fn pack(&self, label: &str) -> PathBuf {
        let packed = self.workspace().join(label);
        let output = run_cli("pack", &[&self.0, &packed], 0);
        assert!(output.stderr.is_empty(), "{output:?}");
        packed
    }

    fn digest(&self, file: &str) -> String {
        sha256_hex(&fs::read(self.0.join(file)).unwrap())
    }

    fn grant(&self) -> String {
        format!("{}:{}", self.digest(LIBRARY), self.digest(METADATA))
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

fn xgc(command: &str) -> Command {
    let mut child = Command::new(env!("CARGO_BIN_EXE_xgc"));
    child.arg(command);
    child
}

fn run_cli(command: &str, paths: &[&Path], code: i32) -> Output {
    run_with_exit(xgc(command).args(paths), code)
}

fn run_with_exit(command: &mut Command, code: i32) -> Output {
    let output = command.output().unwrap();
    assert_eq!(
        output.status.code(),
        Some(code),
        "{command:?}\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn assert_cooked_error(dir: &Path, args: &[&str], code: i32, expected: &[&str]) {
    assert_error(
        run_with_exit(xgc("run-cooked").arg(dir).args(args), code),
        expected,
    );
}

fn assert_error(output: Output, expected: &[&str]) {
    assert!(
        !output.status.success() && output.stdout.is_empty(),
        "{output:?}"
    );
    let error = String::from_utf8(output.stderr).unwrap();
    for part in expected {
        assert!(error.contains(*part), "缺少诊断 {part}：{error}");
    }
    assert_eq!(
        error.contains(LOADER_ERROR),
        expected.contains(&LOADER_ERROR),
        "{error}"
    );
}

fn write_reindexed_manifest(path: &Path, manifest: &mut CookManifest) {
    let signed = serde_json::to_vec(&(
        manifest.version,
        &manifest.content,
        &manifest.runtime,
        &manifest.files,
    ))
    .unwrap();
    manifest.signature = blake3::hash(&signed).to_hex().to_string();
    fs::write(path, serde_json::to_vec_pretty(manifest).unwrap()).unwrap();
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
            entries.insert(path.strip_prefix(root).unwrap().to_path_buf(), bytes);
        }
    }
    entries
}
