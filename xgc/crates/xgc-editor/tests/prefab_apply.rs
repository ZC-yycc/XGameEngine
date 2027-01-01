//! M3 三端对表的编辑器部分。只调用正式预览、提交与保存入口，不需要窗口。
use std::path::PathBuf;
use xgc_base::EntityId;
use xgc_editor::{prefab_ops::placement::Mode, EditorState};
use xgc_store::{load_prefab, load_world};
use xgc_world::{
    Component, GlobalTransform, Parent, PrefabInstance, Script, Transform, Value, Velocity, World,
};

const PILLAR_PREFAB: &str = "Prefabs/Pillar.prefab.json";
const PLACEMENT: [f32; 3] = [7.0, 2.0, -4.0];

#[test]
#[ignore = "只操作 XGC_PREFAB_EDIT_PROJECT 中的临时 XGame 副本"]
fn place_pillar_native_project() {
    let project = PathBuf::from(std::env::var_os("XGC_PREFAB_EDIT_PROJECT").unwrap());
    let asset_path = project.join(PILLAR_PREFAB);
    let asset_bytes = std::fs::read(&asset_path).unwrap();
    let mut state = EditorState::open(&project).unwrap();
    let before = state.world().world_data();
    state.edit_placement_path(PILLAR_PREFAB.to_owned());
    let preview = state.preview_placement(Mode::Exact, None).unwrap();
    preview
        .edit_coordinates(&mut state, PLACEMENT.map(|n| n.to_string()))
        .unwrap();
    assert_eq!(state.world().world_data(), before);
    let root = preview.commit(&mut state).unwrap();
    assert_eq!(state.selected(), Some(root));
    let placed = state.world().world_data();
    assert!(state.is_dirty());
    assert_eq!(placed.entities.len(), before.entities.len() + 3);
    assert_eq!(placed.revision, before.revision + 1);
    let root_local = Transform::default();
    let child_local = Transform {
        position: [0., 1.2, 0.],
        ..Default::default()
    };
    let grandchild_local = Transform {
        scale: [0.6; 3],
        ..child_local
    };
    let rows = state.entities();
    let child_of = |parent| {
        rows.iter()
            .find(|row| row.parent == Some(parent))
            .expect("缺少实例子节点")
            .id
    };
    let child = child_of(root);
    let grandchild = child_of(child);
    let world = state.world();
    let root_key = world.key(root).unwrap();
    assert!(world.get::<Parent>(root_key).is_none());
    assert!(world.get::<PrefabInstance>(root_key).unwrap().root);

    let placed_root = Transform {
        position: PLACEMENT,
        ..root_local
    };
    let root_global = GlobalTransform::from_local(&placed_root);
    let child_global = GlobalTransform::compose(&root_global, &child_local);
    let grandchild_global = GlobalTransform::compose(&child_global, &grandchild_local);
    // 提交返回即应具备完整的父链派生值。
    for (id, local, global) in [
        (root, placed_root, root_global),
        (child, child_local, child_global),
        (grandchild, grandchild_local, grandchild_global),
    ] {
        let key = world.key(id).unwrap();
        assert_eq!(world.get::<Transform>(key), Some(&local), "实体 {id}");
        assert_eq!(
            world.get::<GlobalTransform>(key),
            Some(&global),
            "实体 {id} 的全局变换"
        );
    }

    assert!(state.undo().unwrap());
    assert_eq!(state.world().world_data(), before);
    assert!(!state.can_undo() && state.can_redo());
    assert!(state.redo().unwrap());
    assert_eq!(state.world().world_data(), placed);
    assert!(state.can_undo() && !state.can_redo());
    state.save().unwrap();
    assert!(!state.is_dirty());
    assert_eq!(
        load_world(state.path().unwrap()).unwrap(),
        state.world().world_data()
    );
    assert_eq!(std::fs::read(asset_path).unwrap(), asset_bytes);
}

#[test]
#[ignore = "需 XGC_APPLY_PROJECT 指向 XGame 项目副本"]
fn structural_apply_native_project() {
    let project =
        PathBuf::from(std::env::var_os("XGC_APPLY_PROJECT").expect("须指定 XGame 项目副本"));
    let entity = EntityId::from_raw(
        std::env::var("XGC_APPLY_ENTITY")
            .unwrap_or_else(|_| "40".into())
            .parse()
            .expect("实例成员实体 ID 应为十进制"),
    );
    let asset_path = project.join(PILLAR_PREFAB);
    let meta_path = project.join(format!("{PILLAR_PREFAB}.meta"));
    let meta_bytes = std::fs::read(&meta_path).unwrap();
    let mut state = EditorState::open(&project).unwrap();
    let scene_path = state.path().unwrap().to_owned();
    assert!(
        state
            .world()
            .get::<PrefabInstance>(state.world().key(entity).unwrap())
            .is_some(),
        "实体 {entity} 必须是预制体实例成员"
    );
    state.select(Some(entity));
    let scene_before = std::fs::read(&scene_path).unwrap();
    let asset_before_bytes = std::fs::read(&asset_path).unwrap();
    let asset_before = load_prefab(&asset_path).unwrap().into_flat().unwrap();
    let raw_fields = |world: &xgc_world::World, id: u64, component: xgc_world::ComponentId| {
        world.entity_data(EntityId::from_raw(id)).and_then(|data| {
            data.components
                .iter()
                .find(|item| item.component == component)
                .map(|item| item.fields.clone())
        })
    };
    let mut asset_world = World::new();
    asset_world.restore_world_data(&asset_before).unwrap();
    let root_transform = raw_fields(&asset_world, 36, Transform::ID);
    let root_parent = raw_fields(&asset_world, 36, Parent::ID);
    let member_transform = raw_fields(&asset_world, 37, Transform::ID);
    let member_parent = raw_fields(&asset_world, 37, Parent::ID);

    // ① 加组件：Built-in Velocity、插件注册键 behaviors.spinner、script.lua 及其路径。
    state.add_component(entity, "core.velocity").unwrap();
    state.add_component(entity, "behaviors.spinner").unwrap();
    state.add_component(entity, "script.lua").unwrap();
    state
        .edit_field(
            entity,
            Script::ID.0,
            "paths",
            Value::List(vec![Value::String("Scripts/Spinner.lua".into())]),
        )
        .unwrap();
    let review = state.preview_prefab().unwrap();
    assert!(review.view(&state).unwrap().current(&state));
    assert_eq!(std::fs::read(&asset_path).unwrap(), asset_before_bytes);
    assert!(review.commit(&mut state).unwrap() > 0);
    assert_eq!(
        std::fs::read(&scene_path).unwrap(),
        scene_before,
        "Apply 只写资产，不落盘草稿场景"
    );
    assert_ne!(std::fs::read(&asset_path).unwrap(), asset_before_bytes);
    assert_eq!(std::fs::read(&meta_path).unwrap(), meta_bytes);
    // 先取出世界当前组件目录（含插件注册键）；后续要继续编辑同一世界。
    let project_registry = state.world().registry();
    let check_asset = |expect_paths: &[&str], expect_velocity: bool, expect_plugin: bool| {
        let asset = load_prefab(&asset_path).unwrap().into_flat().unwrap();
        assert_eq!(
            asset
                .entities
                .iter()
                .map(|item| item.id)
                .collect::<Vec<_>>(),
            vec![
                EntityId::from_raw(36),
                EntityId::from_raw(37),
                EntityId::from_raw(38)
            ],
            "结构 Apply 必须保留资产成员原 ID"
        );
        // 资产此时带项目注册键（behaviors.spinner）；用同一组件目录还原，避免把插件组件判成未注册。
        let mut world = World::with_project_registry(&project_registry).unwrap();
        world.restore_world_data(&asset).unwrap();
        assert_eq!(raw_fields(&world, 36, Transform::ID), root_transform);
        assert_eq!(raw_fields(&world, 36, Parent::ID), root_parent);
        assert_eq!(raw_fields(&world, 37, Transform::ID), member_transform);
        assert_eq!(raw_fields(&world, 37, Parent::ID), member_parent);
        let key = world.key(EntityId::from_raw(37)).unwrap();
        assert_eq!(
            world.get::<Velocity>(key).is_some(),
            expect_velocity,
            "Velocity 增删应同步到资产成员 37"
        );
        let data = world.entity_data(EntityId::from_raw(37)).unwrap();
        let has_plugin = data
            .components
            .iter()
            .any(|item| item.component.0 == 2147483649);
        assert_eq!(has_plugin, expect_plugin, "插件注册键增删应同步到资产");
        let script = world.get::<Script>(key).unwrap();
        let expected: Vec<String> = expect_paths
            .iter()
            .map(|item| (*item).to_string())
            .collect();
        assert_eq!(script.paths, expected);
    };
    check_asset(&["Scripts/Spinner.lua"], true, true);
    assert!(state.is_dirty());
    assert_eq!(state.selected(), Some(entity));
    // 保存第一轮：草稿场景落盘，与编辑器世界一致。
    state.save().unwrap();
    assert!(!state.is_dirty());
    assert_eq!(load_world(&scene_path).unwrap(), state.world().world_data());
    let scene_round1 = std::fs::read(&scene_path).unwrap();
    assert_ne!(scene_round1, scene_before);

    // ② 改脚本路径并删组件：再 Apply 只写资产，撤销历史与场景磁盘在 Save 前不动。
    state
        .edit_field(
            entity,
            Script::ID.0,
            "paths",
            Value::List(vec![
                Value::String("Scripts/Spinner.lua".into()),
                Value::String("Scripts/Jumper.lua".into()),
            ]),
        )
        .unwrap();
    state.remove_component(entity, Velocity::ID.0).unwrap();
    state.remove_component(entity, 2147483649).unwrap();
    let previous = std::fs::read(&asset_path).unwrap();
    let review = state.preview_prefab().unwrap();
    assert!(review.view(&state).unwrap().current(&state));
    assert_eq!(std::fs::read(&asset_path).unwrap(), previous);
    assert!(review.commit(&mut state).unwrap() > 0);
    assert_eq!(
        std::fs::read(&scene_path).unwrap(),
        scene_round1,
        "第二轮 Apply 仍不写草稿场景"
    );
    check_asset(&["Scripts/Spinner.lua", "Scripts/Jumper.lua"], false, false);
    assert_eq!(std::fs::read(&meta_path).unwrap(), meta_bytes);
    state.save().unwrap();
    assert!(!state.is_dirty());
    let saved = load_world(&scene_path).unwrap();
    assert_eq!(saved, state.world().world_data());
    println!(
        "结构性 Apply 已保存 {}：资产成员 36/37/38，场景 revision {}，next_id {}",
        scene_path.display(),
        saved.revision,
        saved.next_id
    );
}

#[test]
#[ignore = "需 XGC_PREFAB_REVERT_PROJECT 指向已两轮写回的临时 XGame 副本"]
fn revert_pillar_native_project() {
    let project = PathBuf::from(std::env::var_os("XGC_PREFAB_REVERT_PROJECT").unwrap());
    let mut state = EditorState::open(&project).unwrap();
    let scene = state.path().unwrap().to_owned();
    let scene_bytes = std::fs::read(&scene).unwrap();
    let sources = || {
        [
            PILLAR_PREFAB,
            "Prefabs/Pillar.prefab.json.meta",
            "project.xgc",
        ]
        .map(|file| std::fs::read(project.join(file)).unwrap())
    };
    let originals = sources();
    let before = state.world().world_data();
    assert_eq!(
        (before.revision, before.next_id, before.entities.len()),
        (8, 42, 27)
    );

    // 写回来自第二棵树。属性面板仍锁住它，工具栏命令只应还原当前选中的第一棵树。
    let id = EntityId::from_raw;
    state.select(Some(id(40)));
    state.toggle_inspector_pin();
    state.select(Some(id(23)));
    assert_eq!(state.inspected(), Some(id(40)));
    let world = state.world();
    let root = world.key(id(22)).unwrap();
    assert!(world.get::<Parent>(root).is_none());
    assert_eq!(
        world.get::<Transform>(root).unwrap().position,
        [-9., 0.5, 0.]
    );
    assert!(world.get::<Script>(world.key(id(23)).unwrap()).is_none());
    let scripts = world.get::<Script>(world.key(id(40)).unwrap()).unwrap();
    assert_eq!(scripts.paths, ["Scripts/Spinner.lua", "Scripts/Jumper.lua"]);

    // 整树成员各更新一次修订。除 23 增加脚本，连同父链、派生变换、来源标记和另一实例均应原样保留。
    let mut expected = before.clone();
    expected.revision += 1;
    for n in 22..=24 {
        let row = expected
            .entities
            .iter_mut()
            .find(|row| row.id == id(n))
            .unwrap();
        row.revision = expected.revision;
        if n == 23 {
            row.components
                .push(xgc_world::ComponentData::from_component(scripts));
            row.components
                .sort_by_key(|component| component.component.0);
        }
    }
    assert_eq!(state.revert_selected_prefab().unwrap(), 3);
    assert_eq!(state.selected(), Some(id(23)));
    assert_eq!(state.inspected(), Some(id(40)));
    assert_eq!(state.world().world_data(), expected);
    assert!(state.is_dirty() && state.can_undo() && !state.can_redo());
    assert_eq!(std::fs::read(&scene).unwrap(), scene_bytes);
    assert_eq!(sources(), originals);

    assert!(state.undo().unwrap());
    assert_eq!(state.world().world_data(), before);
    assert!(!state.is_dirty() && !state.can_undo() && state.can_redo());
    assert!(state.redo().unwrap());
    assert_eq!(state.world().world_data(), expected);
    assert_eq!(std::fs::read(&scene).unwrap(), scene_bytes);
    assert_eq!(sources(), originals);

    state.save().unwrap();
    assert!(!state.is_dirty());
    assert_eq!(load_world(&scene).unwrap(), expected);
    assert_eq!(
        EditorState::open(&project).unwrap().world().world_data(),
        expected
    );
    assert_eq!(sources(), originals);
}
