//! 真实项目的工具栏结构性 Apply 验收。

use std::path::PathBuf;
use std::time::Instant;

use xgc_base::EntityId;
use xgc_store::{load_prefab, load_world};
use xgc_world::{Component, Parent, PrefabInstance, Script, Transform, Value, Velocity, World};

use super::{click, egui, EditorApp, EditorState, PILLAR_PREFAB};

/// XGame 项目副本上的结构性 Apply：成员 40（资产成员 37）先加组件（Velocity、插件注册键
/// behaviors.spinner、Script 路径），再改 Script 路径并删掉两个组件；两轮都走工具栏
/// Apply/Save 真实按钮。三入口字节对表由 `acceptance/m3-apply/verify.py` 比较。
#[test]
#[ignore = "需 XGC_APPLY_PROJECT 指向 XGame 项目副本"]
fn toolbar_structural_apply_native_project() {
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
    let mut app = EditorApp::new(state, Default::default());
    let ctx = egui::Context::default();
    let now = Instant::now();
    click(&mut app, &ctx, now, "Apply");
    assert_eq!(std::fs::read(&asset_path).unwrap(), asset_before_bytes);
    click(&mut app, &ctx, now, "Apply Changes");
    assert!(
        app.status
            .as_deref()
            .is_some_and(|status| status.starts_with("Applied ")),
        "Apply 状态异常：{:?}",
        app.status
    );
    assert_eq!(
        std::fs::read(&scene_path).unwrap(),
        scene_before,
        "Apply 只写资产，不落盘草稿场景"
    );
    assert_ne!(std::fs::read(&asset_path).unwrap(), asset_before_bytes);
    assert_eq!(std::fs::read(&meta_path).unwrap(), meta_bytes);
    // 先取出世界当前组件目录（含插件注册键）；后续 click(&mut app) 期间不能借用 app 本身。
    let project_registry = app.state.world().registry();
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
    assert!(app.state.is_dirty());
    assert_eq!(app.state.selected(), Some(entity));
    // 保存第一轮：草稿场景落盘，与编辑器世界一致。
    click(&mut app, &ctx, now, "Save");
    assert_eq!(app.status.as_deref(), Some("Saved"));
    assert_eq!(
        load_world(&scene_path).unwrap(),
        app.state.world().world_data()
    );
    let scene_round1 = std::fs::read(&scene_path).unwrap();
    assert_ne!(scene_round1, scene_before);

    // ② 改脚本路径并删组件：再 Apply 只写资产，撤销历史与场景磁盘在 Save 前不动。
    app.state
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
    app.state.remove_component(entity, Velocity::ID.0).unwrap();
    app.state.remove_component(entity, 2147483649).unwrap();
    let previous = std::fs::read(&asset_path).unwrap();
    click(&mut app, &ctx, now, "Apply");
    assert_eq!(std::fs::read(&asset_path).unwrap(), previous);
    click(&mut app, &ctx, now, "Apply Changes");
    assert!(
        app.status
            .as_deref()
            .is_some_and(|status| status.starts_with("Applied ")),
        "第二轮 Apply 状态异常：{:?}",
        app.status
    );
    assert_eq!(
        std::fs::read(&scene_path).unwrap(),
        scene_round1,
        "第二轮 Apply 仍不写草稿场景"
    );
    check_asset(&["Scripts/Spinner.lua", "Scripts/Jumper.lua"], false, false);
    assert_eq!(std::fs::read(&meta_path).unwrap(), meta_bytes);
    click(&mut app, &ctx, now, "Save");
    assert_eq!(app.status.as_deref(), Some("Saved"));
    let saved = load_world(&scene_path).unwrap();
    assert_eq!(saved, app.state.world().world_data());
    println!(
        "工具栏结构性 Apply 已保存 {}：资产成员 36/37/38，场景 revision {}，next_id {}",
        scene_path.display(),
        saved.revision,
        saved.next_id
    );
}
