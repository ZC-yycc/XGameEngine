//! 项目清单会话：只按登记过的相对路径读场景。

use xgc_base::EntityId;
use xgc_store::{
    load_project, save_project, save_world, ProjectContent, ProjectManifest, ProjectSession,
    SceneCatalog, SceneFile, PROJECT_FORMAT_VERSION,
};
use xgc_world::{Name, Transform, World};

fn temp(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "xgc_session_{name}_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn preview_checks_the_real_folder_and_scene_without_reserving_either() {
    use xgc_store::project::CreationIssue;
    let parent = temp("preview");
    let root = parent.join("试作 关卡");
    let preview = |first| ProjectSession::preview_creation(&root, first);
    assert_eq!(
        preview("起点.json").unwrap(),
        (
            parent.canonicalize().unwrap().join("试作 关卡"),
            "scenes/起点.json".into()
        )
    );
    assert_eq!(preview("A.prefab.json"), Err(CreationIssue::FirstScene));
    assert!(!root.exists());
    std::fs::create_dir(&root).unwrap();
    assert!(preview("Main").is_ok());
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
    std::fs::write(root.join("project.xgc"), b"mine").unwrap();
    assert_eq!(preview("Main"), Err(CreationIssue::Occupied));
    assert_eq!(
        ProjectSession::preview_creation(&root.join("nested"), "Main"),
        Err(CreationIssue::Folder)
    );
    assert!(ProjectSession::create(&root, "Main", &World::new(), &[]).is_err());
    assert_eq!(std::fs::read(root.join("project.xgc")).unwrap(), b"mine");
    std::fs::remove_file(root.join("project.xgc")).unwrap();
    std::fs::remove_dir(&root).unwrap();
    std::fs::remove_dir(parent).unwrap();
}

#[test]
fn failed_seed_preserves_the_empty_folder_and_never_publishes_a_manifest() {
    let parent = temp("seed");
    let root = parent.join("起步");
    std::fs::create_dir(&root).unwrap();
    for invalid in [
        "../outside.lua",
        "project.xgc",
        "input.ron",
        "Scripts/Play.lua",
    ] {
        let assets: &[(&str, &[u8])] = &[("Scripts/Play.lua", b"-- one"), (invalid, b"-- two")];
        assert!(ProjectSession::create(&root, "Main", &World::new(), assets).is_err());
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
        assert!(!parent.join("outside.lua").exists());
    }
    std::fs::remove_dir(&root).unwrap();
    std::fs::remove_dir(parent).unwrap();
}

fn manifest() -> ProjectManifest {
    ProjectManifest {
        format_version: PROJECT_FORMAT_VERSION,
        game_id: "ab1234567890abcdeffedcba09876543".parse().unwrap(),
        next_entity_id: 2,
        name: "demo".to_string(),
        scene_catalog: SceneCatalog::from_world_paths("scenes/main.json", ["scenes/main.json"]),
        content: ProjectContent {
            models: "Resources".to_string(),
            textures: "Resources".to_string(),
            audio: "Resources".to_string(),
            shaders: None,
            prefabs: "Prefabs".to_string(),
            scripts: "Scripts".to_string(),
        },
        search_paths: Vec::new(),
        input: None,
        render: Default::default(),
        quality: Default::default(),
        layers: Default::default(),
        native_plugins: Vec::new(),
    }
}

#[test]
fn opens_a_directory_and_rejects_unregistered_scenes() {
    let dir = temp("open");
    let mut world = World::new();
    world.spawn((
        Name {
            value: "hero".to_string(),
        },
        Transform::default(),
    ));
    save_world(&dir.join("scenes/main.json"), &world.world_data()).unwrap();
    save_project(&dir.join("project.xgc"), &manifest()).unwrap();

    let session = ProjectSession::open(&dir).unwrap();
    assert_eq!(session.manifest().name, "demo");
    assert_eq!(session.root(), dir.as_path());
    assert_eq!(session.load_entry().unwrap().entities.len(), 1);

    let mut active = World::new();
    session
        .restore_scene("scenes/main.json", &mut active)
        .unwrap();
    assert_eq!(active.world_data(), world.world_data());
    let error = session
        .restore_scene("scenes/other.json", &mut active)
        .unwrap_err();
    assert!(error.contains("没有登记"), "{error}");
    assert_eq!(active.world_data(), world.world_data());

    let err = session.load_scene("scenes/other.json").unwrap_err();
    assert!(err.to_string().contains("没有登记"), "{err}");
    let err = session.scene_path("../escape.json").unwrap_err();
    assert!(err.to_string().contains("不合法"), "{err}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn authoring_load_checks_the_latest_scene_registration() {
    let dir = temp("authoring-registration");
    let path = dir.join("project.xgc");
    let mut project = manifest();
    let main = "scenes/main.json";
    let other = "scenes/other.json";
    project.scene_catalog = SceneCatalog::from_world_paths(main, [main, other]);
    save_project(&path, &project).unwrap();
    let world = World::new().world_data();
    save_world(&dir.join(main), &world).unwrap();
    save_world(&dir.join(other), &world).unwrap();
    let session = ProjectSession::open(&dir).unwrap();
    let (_, _, original) = session.load_scene_for_authoring(main).unwrap();

    project.scene_catalog = SceneCatalog::from_world_paths(other, [other]);
    save_project(&path, &project).unwrap();
    let error = session.load_scene_for_authoring(main).unwrap_err();
    assert!(error.to_string().contains("场景登记已变"), "{error}");
    assert_eq!(std::fs::read(dir.join(main)).unwrap(), original);
    assert_eq!(session.load_scene_for_authoring(other).unwrap().1, world);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn reservations_from_concurrent_sessions_are_disjoint_and_preserve_project_changes() {
    let dir = temp("concurrent-ids");
    let path = dir.join("project.xgc");
    let original = manifest();
    save_project(&path, &original).unwrap();
    let mut first = ProjectSession::open(&dir).unwrap();
    let mut second = ProjectSession::open(&path).unwrap();
    let mut edited = original.clone();
    edited.name = "在发号前改名".into();
    save_project(&path, &edited).unwrap();
    let barrier = std::sync::Barrier::new(2);
    let mut ranges = std::thread::scope(|scope| {
        let a = scope.spawn(|| {
            barrier.wait();
            first.reserve_entity_ids(8, EntityId::from_raw(2)).unwrap()
        });
        let b = scope.spawn(|| {
            barrier.wait();
            second.reserve_entity_ids(8, EntityId::from_raw(2)).unwrap()
        });
        [a.join().unwrap(), b.join().unwrap()]
    });
    ranges.sort_by_key(|range| range.start);
    assert_eq!(ranges, [2..10, 10..18]);
    let mut on_disk = edited;
    on_disk.next_entity_id = 18;
    assert_eq!(load_project(&path).unwrap(), on_disk);
    let bytes = std::fs::read(&path).unwrap();
    assert!(save_project(&path, &original)
        .unwrap_err()
        .to_string()
        .contains("不能回退"));
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn reserves_last_id_and_rejects_exhaustion_without_advancing() {
    let dir = temp("exhausted-ids");
    let path = dir.join("project.xgc");
    let mut manifest = manifest();
    manifest.next_entity_id = EntityId::MAX_ASSIGNABLE_RAW;
    save_project(&path, &manifest).unwrap();
    let mut session = ProjectSession::open(&dir).unwrap();
    let last = EntityId::from_raw(EntityId::MAX_ASSIGNABLE_RAW);
    let original = std::fs::read(&path).unwrap();
    assert!(session
        .reserve_entity_ids(2, last)
        .unwrap_err()
        .to_string()
        .contains("耗尽"));
    assert_eq!(std::fs::read(&path).unwrap(), original);
    assert_eq!(
        session.reserve_entity_ids(1, last).unwrap(),
        last.raw()..u64::MAX
    );
    let exhausted = std::fs::read(&path).unwrap();
    assert!(session
        .reserve_entity_ids(1, last)
        .unwrap_err()
        .to_string()
        .contains("耗尽"));
    assert_eq!(std::fs::read(&path).unwrap(), exhausted);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn manifest_roundtrips_through_disk() {
    let dir = temp("roundtrip");
    let manifest = manifest();
    let path = dir.join("project.xgc");
    save_project(&path, &manifest).unwrap();
    assert_eq!(load_project(&path).unwrap(), manifest);
    assert!(!std::fs::read_to_string(path).unwrap().contains("layers:"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn distinguishes_scene_paths_from_build_order_and_world_files() {
    let dir = temp("scene-catalog");
    let path = dir.join("project.xgc");
    let mut project = manifest();
    let catalog = &mut project.scene_catalog;
    catalog.entry_scene = r" Scenes\Main.json ".into();
    catalog.files[0].scene = "Scenes/Main.json".into();
    catalog.files.push(SceneFile {
        scene: "Scenes/Other.json".into(),
        world: "scenes/other.json".into(),
    });
    // 入口与文件登记独立，空关卡列表也应逐字保留。
    save_project(&path, &project).unwrap();
    let session = ProjectSession::open(&path).unwrap();
    assert_eq!(session.manifest(), &project);
    assert_eq!(session.entry_scene(), "scenes/main.json");
    assert!(session.manifest().scene_catalog.build_order.is_empty());
    assert_eq!(
        session.scene_path(r"./scenes\other.json").unwrap(),
        dir.join("scenes/other.json")
    );
    assert!(session.scene_path("Scenes/Other.json").is_err());

    project.scene_catalog.build_order = vec!["Scenes/Other.json".into()];
    save_project(&path, &project).unwrap();
    let original = std::fs::read(&path).unwrap();
    let mut duplicate = project.clone();
    duplicate.scene_catalog.files[1].world = "Scenes/MAIN.json".into();
    let mut unregistered = project.clone();
    unregistered.scene_catalog.build_order[0] = "Scenes/Absent.json".into();
    let mut escape = project.clone();
    escape.scene_catalog.files[1].world = "../outside.json".into();
    for (invalid, diagnosis) in [
        (duplicate, "同一世界路径"),
        (unregistered, "build_order 场景没有登记"),
        (escape, "files.world 不合法"),
    ] {
        let rejected = save_project(&path, &invalid).unwrap_err().to_string();
        assert!(rejected.contains(diagnosis), "{rejected}");
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn manifest_preserves_collision_overrides() {
    let dir = temp("layer-roundtrip");
    let path = dir.join("project.xgc");
    let original = ron::ser::to_string(&manifest()).unwrap();
    let fields = original.strip_prefix('(').unwrap();
    let source = format!(
        r#"(layers:(names:{{3:"Pickup",31:"Ghost"}},masks:{{3:2147483648,31:0}}),{fields}"#
    );
    std::fs::write(&path, source).unwrap();
    let parsed = load_project(&path).unwrap();
    save_project(&path, &parsed).unwrap();
    assert_eq!(load_project(&path).unwrap(), parsed);
    assert_eq!(
        serde_json::to_value(parsed).unwrap()["layers"],
        serde_json::json!({
            "names": {"3": "Pickup", "31": "Ghost"},
            "masks": {"3": 2147483648u32, "31": 0},
        })
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn rejects_out_of_range_layers_at_manifest_boundaries() {
    let dir = temp("bad-layers");
    let path = dir.join("project.xgc");
    let original = ron::ser::to_string(&manifest()).unwrap();
    let fields = original.strip_prefix('(').unwrap();
    for invalid in [r#"names:{32:"Unknown"}"#, "masks:{32:0}"] {
        let source = format!("(layers:({invalid}),{fields}");
        let parsed = ron::from_str(&source).unwrap();
        std::fs::write(&path, &source).unwrap();
        let read = load_project(&path).unwrap_err().to_string();
        let write = save_project(&path, &parsed).unwrap_err().to_string();
        for message in [read, write] {
            assert!(
                message.contains("layers") && message.contains("32"),
                "{message}"
            );
        }
        assert_eq!(std::fs::read_to_string(&path).unwrap(), source);
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
