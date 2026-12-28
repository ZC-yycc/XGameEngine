//! 项目插件格式、只读目录和过期会话写入回归。

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use xgc_base::EntityId;
use xgc_store::{
    load_project, save_project, save_world, NativePluginDeclaration, NativePluginGrant,
    ProjectContent, ProjectManifest, ProjectSession, SceneCatalog, StoreError,
    PROJECT_FORMAT_VERSION,
};
use xgc_world::World;

const SCENE: &str = "scenes/main.json";
static NEXT_FIXTURE: AtomicU64 = AtomicU64::new(0);

struct Fixture {
    dir: PathBuf,
    manifest_path: PathBuf,
    manifest: ProjectManifest,
}

impl Fixture {
    fn new() -> Self {
        let sequence = NEXT_FIXTURE.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "xgc_native_catalog_{}_{}_{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            sequence,
        ));
        fs::create_dir_all(dir.join("Plugins")).unwrap();
        let manifest = ProjectManifest {
            format_version: PROJECT_FORMAT_VERSION,
            game_id: "ab1234567890abcdeffedcba09876543".parse().unwrap(),
            next_entity_id: 10,
            name: "Native catalog fixture".into(),
            scene_catalog: SceneCatalog::from_world_paths(SCENE, [SCENE]),
            content: ProjectContent {
                models: "Models".into(),
                textures: "Textures".into(),
                audio: "Audio".into(),
                shaders: None,
                prefabs: "Prefabs".into(),
                scripts: "Scripts".into(),
            },
            search_paths: Vec::new(),
            input: None,
            render: Default::default(),
            quality: Default::default(),
            layers: Default::default(),
            native_plugins: Vec::new(),
        };
        Self {
            manifest_path: dir.join("project.xgc"),
            dir,
            manifest,
        }
    }

    fn save(&self) {
        save_project(&self.manifest_path, &self.manifest).unwrap();
    }

    fn open(&self) -> ProjectSession {
        ProjectSession::open(&self.dir).unwrap()
    }

    fn reject_open(&self, message: &str) {
        assert_format(ProjectSession::open(&self.dir).unwrap_err(), message);
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn declaration() -> NativePluginDeclaration {
    NativePluginDeclaration {
        metadata: "Plugins/one.json".into(),
        library: "Plugins/one.dll".into(),
        metadata_sha256: "a".repeat(64),
        library_sha256: "b".repeat(64),
    }
}

fn assert_format(error: StoreError, needle: &str) {
    assert!(
        matches!(&error, StoreError::Format(message) if message.contains(needle)),
        "{error}"
    );
}

#[test]
fn manifest_v5_defaults_to_shared_builtins_and_rejects_previous_versions() {
    let fixture = Fixture::new();
    assert_eq!(PROJECT_FORMAT_VERSION, 5);
    fixture.save();
    let raw = fs::read_to_string(&fixture.manifest_path).unwrap();
    assert!(!raw.contains("native_plugins"));
    let first = fixture.open();
    let second = fixture.open();
    assert!(first.manifest().native_plugins.is_empty());
    first
        .manifest()
        .require_no_native_plugins("fixture")
        .unwrap();
    assert!(std::ptr::eq(
        first.project_components(),
        second.project_components()
    ));
    assert!(first
        .project_components()
        .registry()
        .by_name("core.name")
        .is_some());
    for version in [1, 2, 3, 4] {
        let mut old = fixture.manifest.clone();
        old.format_version = version;
        fs::write(&fixture.manifest_path, ron::ser::to_string(&old).unwrap()).unwrap();
        fixture.reject_open(&format!("版本 {version} 不受支持"));
    }
}

#[test]
fn declaration_round_trips_strictly_without_opening_files() {
    let mut fixture = Fixture::new();
    fixture.manifest.native_plugins.push(declaration());
    fixture.save();
    let loaded = load_project(&fixture.manifest_path).unwrap();
    assert_eq!(loaded.native_plugins, [declaration()]);
    assert_format(
        loaded.require_no_native_plugins("fixture").unwrap_err(),
        "native_plugins",
    );
    let raw = fs::read_to_string(&fixture.manifest_path).unwrap();
    let unknown = raw.replace("library_sha256:", "enabled: true, library_sha256:");
    assert_ne!(raw, unknown);
    fs::write(&fixture.manifest_path, unknown).unwrap();
    fixture.reject_open("enabled");
}

#[test]
fn manifest_rejects_noncanonical_digests_and_unsafe_or_duplicate_paths() {
    let fixture = Fixture::new();
    for bad in [
        "a".repeat(63),
        "A".repeat(64),
        "g".repeat(64),
        "中".repeat(32),
    ] {
        let mut manifest = fixture.manifest.clone();
        manifest.native_plugins.push(NativePluginDeclaration {
            metadata_sha256: bad,
            ..declaration()
        });
        assert_format(
            manifest.validate().unwrap_err(),
            "native_plugins.metadata_sha256",
        );
    }
    for bad in [
        "../one.dll",
        "C:/one.dll",
        "Plugins/one.dll:ads",
        "Plugins/CON.dll",
    ] {
        let mut manifest = fixture.manifest.clone();
        manifest.native_plugins.push(NativePluginDeclaration {
            library: bad.into(),
            ..declaration()
        });
        assert_format(manifest.validate().unwrap_err(), "native_plugins.library");
    }
    for reserved in [
        "project.xgc",
        ".xgc-project.lock",
        ".xgc-prefab-apply.pending/lib.dll",
    ] {
        let mut manifest = fixture.manifest.clone();
        manifest.native_plugins.push(NativePluginDeclaration {
            library: reserved.into(),
            ..declaration()
        });
        assert_format(
            manifest.validate().unwrap_err(),
            "不能占用项目清单、锁或恢复日志路径",
        );
    }
    let mut manifest = fixture.manifest.clone();
    manifest.native_plugins.push(NativePluginDeclaration {
        library: "Plugins\\./one.json".into(),
        ..declaration()
    });
    assert_format(manifest.validate().unwrap_err(), "路径重复");
    manifest.native_plugins = vec![declaration(), declaration()];
    assert_format(manifest.validate().unwrap_err(), "路径重复");
}

#[test]
fn grants_parse_only_two_exact_lowercase_sha256_digests() {
    let library = "a".repeat(64);
    let metadata = "b".repeat(64);
    let token = format!("{library}:{metadata}");
    let grant: NativePluginGrant = token.parse().unwrap();
    assert_ne!(grant, format!("{metadata}:{library}").parse().unwrap());
    for bad in [
        library.clone(),
        format!("{library}{metadata}"),
        format!("{library}::{metadata}"),
        format!("{}:{metadata}", &library[..63]),
        format!("{library}:{}", metadata.to_uppercase()),
        format!("{}:{metadata}", library.to_uppercase()),
        format!("{library}:{}", "é".repeat(32)),
        format!(" {token}"),
        format!("{token}\n"),
    ] {
        assert!(bad.parse::<NativePluginGrant>().is_err(), "{bad:?}");
    }
}

#[test]
fn an_empty_project_accepts_no_grants() {
    let fixture = Fixture::new();
    fixture.save();
    let lock = fixture.dir.join(".xgc-project.lock");
    fs::remove_file(&lock).unwrap();
    let session = fixture.open();
    assert!(session.verified_native_plugins(&[]).unwrap().is_empty());
    let grant = format!("{}:{}", "0".repeat(64), "1".repeat(64))
        .parse()
        .unwrap();
    assert_format(
        session.verified_native_plugins(&[grant]).unwrap_err(),
        "多余授权",
    );
    assert!(!lock.exists());
}

#[cfg(not(windows))]
#[test]
fn unsupported_platform_refuses_declared_dlls_before_any_file_reads() {
    let mut fixture = Fixture::new();
    fixture.manifest.native_plugins.push(declaration());
    fixture.save();
    fixture.reject_open("仅支持 Windows");
}

#[test]
fn session_without_plugins_rejects_new_declaration_before_writing() {
    let mut fixture = Fixture::new();
    fixture.save();
    let mut session = fixture.open();
    let data = World::new().world_data();
    let scene = fixture.dir.join(SCENE);
    save_world(&scene, &data).unwrap();
    let scene = scene.canonicalize().unwrap();
    let original = fs::read(&scene).unwrap();
    fixture.manifest.native_plugins.push(declaration());
    fixture.save();
    let manifest = fs::read(&fixture.manifest_path).unwrap();
    let lock = fixture.dir.join(".xgc-project.lock");
    fs::remove_file(&lock).unwrap();
    let changed = "native_plugins 声明已变";
    assert_format(session.verified_native_plugins(&[]).unwrap_err(), changed);
    assert_format(
        session.ensure_native_plugins_unchanged().unwrap_err(),
        changed,
    );
    assert!(!lock.exists(), "只读 guard 不应创建锁文件");
    assert_format(
        session
            .save_scene_if_unchanged(SCENE, &scene, &data, &original)
            .unwrap_err(),
        changed,
    );
    assert_format(
        session
            .reserve_entity_ids(1, EntityId::from_raw(1))
            .unwrap_err(),
        changed,
    );
    assert_eq!(fs::read(scene).unwrap(), original);
    assert_eq!(fs::read(&fixture.manifest_path).unwrap(), manifest);
}

#[cfg(windows)]
mod windows {
    use super::*;
    use serde_json::json;
    use xgc_base::plugin_metadata::MAX_PLUGIN_METADATA_BYTES;
    use xgc_store::{save_prefab, PrefabDefinition};
    use xgc_world::{ComponentData, EntityData, WorldData};

    const DLL: &[u8] = b"not a PE image and not executable";
    const ID: u32 = 0x8000_002a;
    const NAME: &str = "fixture.native";

    fn hex(bytes: &[u8]) -> String {
        xgc_base::sha256(bytes)
            .unwrap()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    fn install(fixture: &mut Fixture, stem: &str, plugin: &str, id: u32, name: &str) {
        let metadata = serde_json::to_vec(&json!({
            "format_version": 1,
            "plugin_id": plugin,
            "components": [{
                "id": id, "name": name, "summary": "静态目录测试",
                "fields": [{"name": "gain", "default": 0.25, "doc": "增益"}],
                "behavior": {"callback_id": 1, "state_len": 0, "hooks": {
                    "update": {"reads": [], "writes": []}
                }}
            }]
        }))
        .unwrap();
        let declaration = NativePluginDeclaration {
            metadata: format!("Plugins/{stem}.json"),
            library: format!("Plugins/{stem}.dll"),
            metadata_sha256: hex(&metadata),
            library_sha256: hex(DLL),
        };
        fs::write(fixture.dir.join(&declaration.metadata), metadata).unwrap();
        fs::write(fixture.dir.join(&declaration.library), DLL).unwrap();
        fixture.manifest.native_plugins.push(declaration);
    }

    #[test]
    fn opening_declared_plugins_is_read_only_and_builds_real_columns_without_loading() {
        let mut fixture = Fixture::new();
        install(&mut fixture, "one", "one", ID, NAME);
        fixture.save();
        let plugin = &fixture.manifest.native_plugins[0];
        let metadata = fixture.dir.join(&plugin.metadata);
        let library = fixture.dir.join(&plugin.library);
        let before = fs::read(&metadata).unwrap();
        let manifest = fs::read(&fixture.manifest_path).unwrap();
        let lock = fixture.dir.join(".xgc-project.lock");
        fs::remove_file(&lock).unwrap();

        let session = fixture.open();
        let components = session.project_components();
        let schema = components.registry().by_name(NAME).unwrap();
        assert_eq!(schema.id, ID);
        let mut entity = EntityData::new(EntityId::from_raw(1));
        let component: ComponentData =
            serde_json::from_value(json!({"component": ID, "fields": []})).unwrap();
        let id = component.component;
        entity.components.push(component);
        let world_data = WorldData {
            next_id: 2,
            entities: vec![entity],
            ..Default::default()
        };
        let mut world = components.create_world();
        world.restore_world_data(&world_data).unwrap();
        assert_eq!(
            world.get_field(EntityId::from_raw(1), id, "gain"),
            Some(schema.fields[0].default.clone())
        );
        assert!(World::validate_data(&world.world_data(), components.registry()).is_empty());
        assert_eq!(fs::read(metadata).unwrap(), before);
        assert_eq!(fs::read(library).unwrap(), DLL);
        assert_eq!(fs::read(&fixture.manifest_path).unwrap(), manifest);
        assert!(!lock.exists());
    }

    fn grant_for(declaration: &NativePluginDeclaration) -> NativePluginGrant {
        format!(
            "{}:{}",
            declaration.library_sha256, declaration.metadata_sha256
        )
        .parse()
        .unwrap()
    }

    #[test]
    fn grants_match_the_exact_pairs_and_hold_original_files_until_dropped() {
        let mut fixture = Fixture::new();
        install(&mut fixture, "one", "one", ID, NAME);
        install(&mut fixture, "two", "two", ID + 1, "fixture.two");
        let metadata = fixture
            .dir
            .join(&fixture.manifest.native_plugins[0].metadata);
        let mut raw_metadata = fs::read(&metadata).unwrap();
        raw_metadata.extend_from_slice(b"\r\n ");
        fs::write(&metadata, &raw_metadata).unwrap();
        fixture.manifest.native_plugins[0].metadata_sha256 = hex(&raw_metadata);
        fixture.save();
        let session = fixture.open();
        let one = &fixture.manifest.native_plugins[0];
        let two = &fixture.manifest.native_plugins[1];
        let first = grant_for(one);
        let second = grant_for(two);
        let unknown = "0".repeat(64);
        let wrong_library = format!("{unknown}:{}", one.metadata_sha256)
            .parse()
            .unwrap();
        let wrong_metadata = format!("{}:{unknown}", one.library_sha256).parse().unwrap();
        for (grants, message) in [
            (vec![], "缺少授权"),
            (vec![first], "缺少授权"),
            (vec![first, second, first], "重复"),
            (vec![first, second, wrong_library], "多余授权"),
            (vec![wrong_library, second], "缺少授权"),
            (vec![wrong_metadata, second], "缺少授权"),
        ] {
            assert_format(
                session.verified_native_plugins(&grants).unwrap_err(),
                message,
            );
        }

        // 授权集合无序，交接顺序仍按声明；描述不能解析后重新序列化。
        let verified = session.verified_native_plugins(&[second, first]).unwrap();
        assert_eq!(verified.len(), 2);
        let library = fixture.dir.join(&one.library);
        let opened_path = xgc_base::opened_file_location(verified[0].library_file())
            .unwrap()
            .0;
        assert_eq!(verified[0].library_path(), opened_path.as_path());
        assert_eq!(verified[0].library_path(), library.canonicalize().unwrap());
        assert_eq!(verified[0].library_sha256(), xgc_base::sha256(DLL).unwrap());
        assert_eq!(verified[0].metadata_bytes(), raw_metadata);
        assert_eq!(
            verified[1].library_path(),
            fixture.dir.join(&two.library).canonicalize().unwrap()
        );
        for path in [&metadata, &library] {
            let err = fs::OpenOptions::new().write(true).open(path).unwrap_err();
            assert_eq!(err.raw_os_error(), Some(32), "{}：{err}", path.display());
        }
        drop(verified);
        fs::write(metadata, raw_metadata).unwrap();
        fs::write(library, DLL).unwrap();
    }

    #[test]
    fn duplicate_plugin_ids_and_component_names_or_ids_are_rejected() {
        for (plugin, id, name, error) in [
            ("one", ID + 1, "fixture.second", "插件 ID 重复"),
            ("two", ID, "fixture.second", "组件 ID 重复"),
            ("two", ID + 1, NAME, "组件名重复"),
            ("two", ID + 1, "core.name", "组件名重复"),
        ] {
            let mut fixture = Fixture::new();
            install(&mut fixture, "one", "one", ID, NAME);
            install(&mut fixture, "two", plugin, id, name);
            fixture.save();
            fixture.reject_open(error);
        }
    }

    #[test]
    fn verifies_actual_digests_bounds_regular_files_and_io_errors() {
        let mut fixture = Fixture::new();
        install(&mut fixture, "one", "one", ID, NAME);
        fixture.save();
        let plugin = &fixture.manifest.native_plugins[0];
        let metadata = fixture.dir.join(&plugin.metadata);
        let library = fixture.dir.join(&plugin.library);
        let original = fs::read(&metadata).unwrap();
        fs::write(&metadata, b"bad metadata").unwrap();
        fixture.reject_open("native_plugins.metadata_sha256（Plugins/one.json）");
        fs::write(&metadata, vec![b' '; MAX_PLUGIN_METADATA_BYTES + 1]).unwrap();
        fixture.reject_open("插件描述文件超出 64 KiB");
        fs::write(metadata, original).unwrap();
        fs::write(&library, b"changed library").unwrap();
        fixture.reject_open("native_plugins.library_sha256（Plugins/one.dll）");
        fs::remove_file(&library).unwrap();
        assert!(
            matches!(ProjectSession::open(&fixture.dir), Err(StoreError::Io(err))
            if err.kind() == std::io::ErrorKind::NotFound && err.to_string().contains("Plugins/one.dll"))
        );
        fs::create_dir(library).unwrap();
        fixture.reject_open("项目根目录内的普通文件");
    }

    #[test]
    fn different_paths_to_the_same_file_are_rejected() {
        let mut fixture = Fixture::new();
        install(&mut fixture, "one", "one", ID, NAME);
        let plugin = &fixture.manifest.native_plugins[0];
        let library = fixture.dir.join(&plugin.library);
        fs::remove_file(&library).unwrap();
        fs::hard_link(fixture.dir.join(&plugin.metadata), library).unwrap();
        fixture.save();
        fixture.reject_open("路径重复或指向同一文件");
    }

    #[test]
    fn rejects_library_symlink_to_outside_project() {
        let mut fixture = Fixture::new();
        let outside = Fixture::new();
        install(&mut fixture, "one", "one", ID, NAME);
        let library = fixture
            .dir
            .join(&fixture.manifest.native_plugins[0].library);
        let external = outside.dir.join("external.dll");
        fs::write(&external, DLL).unwrap();
        fs::remove_file(&library).unwrap();
        if let Err(err) = std::os::windows::fs::symlink_file(&external, &library) {
            if err.raw_os_error() == Some(1314) {
                eprintln!("当前 Windows 未授予创建符号链接的权限");
                return;
            }
            panic!("无法创建测试符号链接：{err}");
        }
        fixture.save();
        fixture.reject_open("项目根目录内的普通文件");
    }

    #[test]
    fn stale_plugin_bytes_block_scene_ids_apply_and_recovery_before_writes() {
        let mut fixture = Fixture::new();
        let data = World::new().world_data();
        let scene = fixture.dir.join(SCENE);
        let prefab = fixture.dir.join("Prefabs/fixture.prefab.json");
        save_world(&scene, &data).unwrap();
        save_prefab(
            &prefab,
            &PrefabDefinition::Flat {
                world: data.clone(),
            },
        )
        .unwrap();
        install(&mut fixture, "one", "one", ID, NAME);
        fixture.save();
        let mut session = fixture.open();
        session.ensure_native_plugins_unchanged().unwrap();
        let scene = scene.canonicalize().unwrap();
        let scene_bytes = fs::read(&scene).unwrap();
        let manifest_bytes = fs::read(&fixture.manifest_path).unwrap();
        let prefab_bytes = fs::read(&prefab).unwrap();
        let plugin = &fixture.manifest.native_plugins[0];
        let grant = grant_for(plugin);
        for (relative, field) in [
            (&plugin.metadata, "native_plugins.metadata_sha256"),
            (&plugin.library, "native_plugins.library_sha256"),
        ] {
            let path = fixture.dir.join(relative);
            let bytes = fs::read(&path).unwrap();
            fs::write(&path, b"externally changed").unwrap();
            assert_format(
                session.verified_native_plugins(&[grant]).unwrap_err(),
                field,
            );
            assert_format(
                session.ensure_native_plugins_unchanged().unwrap_err(),
                field,
            );
            assert_format(
                session
                    .save_scene_if_unchanged(SCENE, &scene, &data, &scene_bytes)
                    .unwrap_err(),
                field,
            );
            assert_format(
                session
                    .reserve_entity_ids(1, EntityId::from_raw(1))
                    .unwrap_err(),
                field,
            );
            assert_format(
                session
                    .apply_prefab_if_unchanged(
                        &prefab,
                        &PrefabDefinition::Flat {
                            world: data.clone(),
                        },
                        &prefab_bytes,
                        &[],
                        |_, _, _| panic!("过期目录不能进入 Apply"),
                    )
                    .unwrap_err(),
                field,
            );
            let pending = fixture.dir.join(".xgc-prefab-apply.pending");
            fs::write(&pending, b"recovery must not open this journal").unwrap();
            assert_format(session.recover_prefab_apply().unwrap_err(), field);
            assert_eq!(
                fs::read(&pending).unwrap(),
                b"recovery must not open this journal"
            );
            fs::remove_file(pending).unwrap();
            fs::write(path, bytes).unwrap();
        }
        assert_eq!(fs::read(scene).unwrap(), scene_bytes);
        assert_eq!(fs::read(&fixture.manifest_path).unwrap(), manifest_bytes);
        assert_eq!(fs::read(prefab).unwrap(), prefab_bytes);
        session.ensure_native_plugins_unchanged().unwrap();
    }
}
