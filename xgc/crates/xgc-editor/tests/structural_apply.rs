//! 项目场景下结构性 Apply（组件增删）保留来源身份、只写共享资产，撤销只回草稿。

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use xgc_base::EntityId;
use xgc_editor::EditorState;
use xgc_store::{
    load_prefab, load_world, save_prefab, save_project, save_world, PrefabDefinition,
    ProjectContent, ProjectManifest,
};
use xgc_world::{Component, Name, Parent, PrefabInstance, Transform, Velocity, World, WorldData};

const SCENE: &str = "scenes/main.json";
const PREFAB: &str = "Prefabs/root.prefab.json";
const GUID: &str = "0123456789abcdef0123456789abcdef";

#[test]
fn project_structural_apply_adds_and_removes_components_and_keeps_identity() {
    let temp = Temp::new();
    let scene = temp.0.join(SCENE);
    let prefab = temp.0.join(PREFAB);
    let meta = temp.0.join(format!("{PREFAB}.meta"));

    write_asset(&prefab);
    fs::write(&meta, format!("(guid: \"{GUID}\")")).unwrap();
    save_world(&scene, &WorldData::default()).unwrap();
    let manifest = ProjectManifest {
        format_version: xgc_store::PROJECT_FORMAT_VERSION,
        game_id: "ab1234567890abcdeffedcba09876543".parse().unwrap(),
        native_plugins: Vec::new(),
        next_entity_id: 10,
        name: "structural".into(),
        scene_catalog: xgc_store::SceneCatalog::from_world_paths(SCENE, [SCENE]),
        content: ProjectContent {
            models: "Resources".into(),
            textures: "Resources".into(),
            audio: "Resources".into(),
            shaders: None,
            prefabs: "Prefabs".into(),
            scripts: "Scripts".into(),
        },
        search_paths: Vec::new(),
        input: None,
        render: Default::default(),
        quality: Default::default(),
        layers: Default::default(),
    };
    save_project(&temp.0.join("project.xgc"), &manifest).unwrap();

    let mut editor = EditorState::open(&temp.0).unwrap();
    let root = editor
        .instantiate_prefab_file(Path::new(PREFAB), Some([7.0, 2.0, -4.0]))
        .unwrap();
    editor.save().unwrap();
    let child = editor
        .entities()
        .into_iter()
        .find_map(|row| (row.id != root).then_some(row.id))
        .expect("实例应包含子成员");
    let root_key = editor.world().key(root).unwrap();
    let child_key = editor.world().key(child).unwrap();
    editor.select(Some(child));
    assert_eq!(
        editor.world().get::<Parent>(child_key).unwrap().entity,
        root
    );
    assert!(editor.world().get::<PrefabInstance>(child_key).is_some());
    let placed = editor.world().get::<Transform>(root_key).unwrap().position;
    let local = editor.world().get::<Transform>(child_key).unwrap().position;
    let scene_placed = fs::read(&scene).unwrap();
    let asset_meta = fs::read(&meta).unwrap();
    let before = load_prefab(&prefab).unwrap().into_flat().unwrap();
    let asset_ids: Vec<EntityId> = before.entities.iter().map(|e| e.id).collect();
    let asset_watermark = before.next_id;
    let mut asset_world = World::new();
    asset_world.restore_world_data(&before).unwrap();
    let asset_position = asset_world
        .get::<Transform>(asset_world.key(asset_ids[0]).unwrap())
        .unwrap()
        .position;
    assert_ne!(
        placed, asset_position,
        "实例摆放与来源资产必须不同，才能检出错误回写"
    );

    // ① 加组件：编辑器草稿加 Velocity → Apply。资产成员保留自身 ID 与父链，根摆放不变，场景磁盘不动。
    editor.add_component(child, "core.velocity").unwrap();
    assert_eq!(editor.apply_selected_prefab().unwrap(), 2);
    assert_eq!(
        fs::read(&scene).unwrap(),
        scene_placed,
        "Apply 不写草稿场景"
    );
    assert_eq!(
        fs::read(&meta).unwrap(),
        asset_meta,
        "Apply 不改 GUID 元数据"
    );
    assert!(editor.is_dirty());
    assert_eq!(editor.selected(), Some(child));
    let asset = load_prefab(&prefab).unwrap().into_flat().unwrap();
    assert_eq!(asset.next_id, asset_watermark, "新增组件不改变资产 ID 水位");
    assert_eq!(
        asset.entities.iter().map(|e| e.id).collect::<Vec<_>>(),
        asset_ids,
        "结构 Apply 保留资产成员原有 ID"
    );
    asset_world.restore_world_data(&asset).unwrap();
    let asset_root = asset_world.key(asset_ids[0]).unwrap();
    let asset_child = asset_world.key(asset_ids[1]).unwrap();
    assert_eq!(
        asset_world.get::<Transform>(asset_root).unwrap().position,
        asset_position,
        "根实体必须保留资产原变换"
    );
    assert_eq!(
        editor.world().get::<Transform>(root_key).unwrap().position,
        placed
    );
    assert_eq!(
        asset_world.get::<Parent>(asset_child).unwrap().entity,
        EntityId::from_raw(1),
        "子成员保留来源父链"
    );
    assert_eq!(
        asset_world.get::<Velocity>(asset_child).unwrap(),
        &Velocity::default(),
        "新增组件按注册缺省值写入资产，与 MCP 命令数据同源"
    );
    assert_eq!(
        asset_world.get::<Transform>(asset_child).unwrap().position,
        local
    );

    // 保存：草稿场景落盘，与编辑器世界逐字段一致。
    editor.save().unwrap();
    assert_eq!(load_world(&scene).unwrap(), editor.world().world_data());

    // ② 删组件：再 Apply 后资产不再有 Velocity；撤销只回草稿，不回滚已写资产。
    editor.remove_component(child, Velocity::ID.0).unwrap();
    assert_eq!(editor.apply_selected_prefab().unwrap(), 2);
    assert!(editor.world().get::<Velocity>(child_key).is_none());
    let asset = load_prefab(&prefab).unwrap().into_flat().unwrap();
    let mut asset_world = World::new();
    asset_world.restore_world_data(&asset).unwrap();
    let asset_child = asset_world.key(EntityId::from_raw(2)).unwrap();
    assert!(asset_world.get::<Velocity>(asset_child).is_none());
    assert_eq!(
        asset_world.get::<Transform>(asset_child).unwrap().position,
        local
    );

    assert!(editor.undo().unwrap());
    assert!(
        editor.world().get::<Velocity>(child_key).is_some(),
        "撤销恢复草稿里的组件"
    );
    let asset = load_prefab(&prefab).unwrap().into_flat().unwrap();
    let mut asset_world = World::new();
    asset_world.restore_world_data(&asset).unwrap();
    let asset_child = asset_world.key(EntityId::from_raw(2)).unwrap();
    assert!(
        asset_world.get::<Velocity>(asset_child).is_none(),
        "撤销只还原草稿，不回滚已经落盘的资产"
    );

    // ③ 撤销后再 Apply：资产重新得到该组件，仍不新增成员 ID。
    assert_eq!(editor.apply_selected_prefab().unwrap(), 2);
    let asset = load_prefab(&prefab).unwrap().into_flat().unwrap();
    assert_eq!(
        asset.entities.iter().map(|e| e.id).collect::<Vec<_>>(),
        vec![EntityId::from_raw(1), EntityId::from_raw(2)]
    );
    let mut asset_world = World::new();
    asset_world.restore_world_data(&asset).unwrap();
    let asset_child = asset_world.key(EntityId::from_raw(2)).unwrap();
    assert!(asset_world.get::<Velocity>(asset_child).is_some());
    let root_link = editor.world().get::<PrefabInstance>(root_key).unwrap();
    assert_eq!(root_link.source_id, 1);
    let child_link = editor.world().get::<PrefabInstance>(child_key).unwrap();
    assert_eq!(child_link.source_id, 2);
    assert_eq!(
        editor
            .world()
            .get::<PrefabInstance>(child_key)
            .unwrap()
            .source,
        format!("guid://{GUID}")
    );
}

fn write_asset(path: &Path) {
    let mut world = World::new();
    // 真实预制体成员 ID 从 1 起；World::new 默认游标是 0，这里显式抬到 1 与项目资产一致。
    world
        .restore_world_data(&WorldData {
            next_id: 1,
            ..WorldData::default()
        })
        .unwrap();
    let root_key = world.spawn((
        Name {
            value: "Pillar".into(),
        },
        Transform {
            position: [2.0, 0.0, 0.0],
            ..Transform::default()
        },
    ));
    let root = world.entity(root_key).unwrap();
    world.spawn((
        Name {
            value: "Top".into(),
        },
        Transform {
            position: [0.0, 1.0, 0.0],
            ..Transform::default()
        },
        Parent { entity: root },
    ));
    save_prefab(
        path,
        &PrefabDefinition::Flat {
            world: world.world_data(),
        },
    )
    .unwrap();
}

struct Temp(PathBuf);

impl Temp {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "xgc-editor-structural-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
