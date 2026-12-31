//! 用 egui 事件走工具栏，回归真实按钮的状态转换。

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use xgc_base::EntityId;
use xgc_store::{load_world, save_prefab, PrefabDefinition};
use xgc_world::{
    Component, GlobalTransform, Name, Parent, PrefabInstance, Transform, Velocity, World,
};

use super::{egui, EditorApp};
use crate::EditorState;

mod structural_apply;

const PILLAR_PREFAB: &str = "Prefabs/Pillar.prefab.json";
const PLACEMENT: [f32; 3] = [7.0, 2.0, -4.0];

fn render(
    app: &mut EditorApp,
    ctx: &egui::Context,
    now: Instant,
    events: Vec<egui::Event>,
) -> egui::FullOutput {
    ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 720.0),
            )),
            events,
            ..Default::default()
        },
        |ctx| {
            egui::TopBottomPanel::top("toolbar").show(ctx, |ui| app.toolbar(ui));
            app.work_windows(ctx);
            app.floating_precise(ctx);
            app.scene_prompt(ctx);
            app.tick_play(ctx, now, None);
        },
    )
}

fn click(app: &mut EditorApp, ctx: &egui::Context, now: Instant, label: &str) {
    // 停靠区首帧测量高度，下一帧再定位点击，避免按未展开的裁剪区域找按钮。
    render(app, ctx, now, Vec::new());
    let output = render(app, ctx, now, Vec::new());
    let pos = output
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            egui::Shape::Text(text) if text.galley.text() == label => {
                Some(text.pos + text.galley.size() * 0.5)
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("工具栏没有 {label}"));
    for pressed in [true, false] {
        render(
            app,
            ctx,
            now,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    }
}

#[test]
fn toolbar_controls_drive_the_play_clock() {
    let mut world = World::new();
    let key = world.spawn((
        Transform::default(),
        Velocity {
            linear: [60.0, 0.0, 0.0],
        },
    ));
    let entity = world.entity(key).unwrap();
    let mut app = EditorApp::new(EditorState::new(world), Default::default());
    let ctx = egui::Context::default();
    let position = |app: &EditorApp| app.state.entity_position(entity).unwrap()[0];
    let fixed = Duration::from_secs_f32(1.0 / 60.0);
    let start = Instant::now();

    click(&mut app, &ctx, start, "Play");
    assert!(app.state.is_playing());
    assert_eq!(position(&app), 0.0);
    let first_step = start + fixed;
    render(&mut app, &ctx, first_step, Vec::new());
    assert_eq!(position(&app), 1.0);

    click(&mut app, &ctx, first_step, "Pause");
    assert!(app.state.is_paused());
    assert!(app.state.play.as_ref().unwrap().last_frame.is_none());
    let later = start + Duration::from_secs(10);
    render(&mut app, &ctx, later, Vec::new());
    assert_eq!(position(&app), 1.0);
    click(&mut app, &ctx, later, "Step");
    assert_eq!(position(&app), 2.0);

    click(&mut app, &ctx, later, "Resume");
    assert!(!app.state.is_paused());
    assert_eq!(position(&app), 2.0);
    render(&mut app, &ctx, later + fixed, Vec::new());
    assert_eq!(position(&app), 3.0);
    click(&mut app, &ctx, later + fixed, "Stop");
    assert!(!app.state.is_playing());
    assert_eq!(position(&app), 0.0);
}

fn save_test_prefab(root: &Path, label: &str, asset: &World) -> PathBuf {
    let path = root.join(format!("{label}.prefab.json"));
    save_prefab(
        &path,
        &PrefabDefinition::Flat {
            world: asset.world_data(),
        },
    )
    .unwrap();
    path
}

fn prefab_app(state: EditorState, path: &Path) -> EditorApp<'static> {
    let mut app = EditorApp::new(state, Default::default());
    app.precise.xyz = PLACEMENT.map(|v| v.to_string());
    app.open_precise(Some(path.to_str().unwrap().to_owned()));
    app
}

fn place_and_replay_prefab(
    app: &mut EditorApp,
    ctx: &egui::Context,
    now: Instant,
    [root_local, child_local, grandchild_local]: [Transform; 3],
) -> EntityId {
    let before = app.state.world().world_data();
    click(app, ctx, now, "Place at XYZ");
    let root = app
        .state
        .selected()
        .unwrap_or_else(|| panic!("Prefab 未选中实例根：{:?}", app.status));
    let placed = app.state.world().world_data();
    assert_eq!(placed.entities.len(), before.entities.len() + 3);
    assert_eq!(placed.revision, before.revision + 1);
    assert!(app.state.is_dirty());

    let rows = app.state.entities();
    let child_of = |parent| {
        rows.iter()
            .find(|row| row.parent == Some(parent))
            .expect("缺少实例子节点")
            .id
    };
    let child = child_of(root);
    let grandchild = child_of(child);
    let world = app.state.world();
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
    // 点击松手即读取世界，确保视口在进入下一帧前就有正确的父链派生值。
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

    click(app, ctx, now, "Undo");
    assert_eq!(app.state.world().world_data(), before);
    assert!(!app.state.can_undo());
    assert!(app.state.can_redo());

    click(app, ctx, now, "Redo");
    assert_eq!(app.state.world().world_data(), placed);
    assert!(app.state.can_undo());
    assert!(!app.state.can_redo());
    root
}

#[test]
fn toolbar_prefab_placement_is_one_edit() {
    let root_local = Transform {
        position: [3.0, -1.0, 5.0],
        rotation: [0.0, 0.0, 1.0, 0.0],
        scale: [2.0, 3.0, 4.0],
    };
    let child_local = Transform {
        position: [1.0, -2.0, 1.5],
        scale: [0.5, 1.0, 0.5],
        ..Default::default()
    };
    let grandchild_local = Transform {
        position: [-1.0, 1.0, 2.0],
        scale: [1.0, 2.0, 1.0],
        ..Default::default()
    };
    let root_global = GlobalTransform::from_local(&root_local);
    let child_global = GlobalTransform::compose(&root_global, &child_local);
    let grandchild_global = GlobalTransform::compose(&child_global, &grandchild_local);
    let mut asset = World::new();
    let root = asset.spawn((root_local, root_global));
    let child = asset.spawn((
        child_local,
        child_global,
        Parent {
            entity: asset.entity(root).unwrap(),
        },
    ));
    asset.spawn((
        grandchild_local,
        grandchild_global,
        Parent {
            entity: asset.entity(child).unwrap(),
        },
    ));
    let scratch = crate::scratch::Scratch::new();
    let prefab = save_test_prefab(&scratch.0, "tree", &asset);
    let mut app = prefab_app(EditorState::demo(), &prefab);

    place_and_replay_prefab(
        &mut app,
        &egui::Context::default(),
        Instant::now(),
        [root_local, child_local, grandchild_local],
    );
}

#[test]
fn toolbar_prefab_placement_without_transform_is_rejected() {
    let mut asset = World::new();
    asset.spawn((Name {
        value: "Empty root".into(),
    },));
    let scratch = crate::scratch::Scratch::new();
    let prefab = save_test_prefab(&scratch.0, "missing_transform", &asset);
    let mut app = prefab_app(EditorState::demo(), &prefab);
    let ctx = egui::Context::default();
    let now = Instant::now();
    let before = app.state.world().world_data();
    let selected = app.state.entities()[0].id;
    app.state.select(Some(selected));

    click(&mut app, &ctx, now, "Place at XYZ");

    assert!(app.status.is_some(), "Prefab 点击应报告摆放失败");
    assert_eq!(
        app.state.world().world_data().entities.len(),
        before.entities.len(),
        "缺少根 Transform 时场景中不应留下实例"
    );
    assert_eq!(app.state.world().world_data(), before);
    assert_eq!(app.state.selected(), Some(selected));
    assert!(!app.state.is_dirty());
    assert!(!app.state.can_undo());
    assert!(!app.state.can_redo());
}

#[test]
#[ignore = "会通过工具栏保存场景，须用 XGC_PREFAB_EDIT_PROJECT 指向 XGame 项目副本"]
fn toolbar_prefab_edit_native_project() {
    let project =
        PathBuf::from(std::env::var_os("XGC_PREFAB_EDIT_PROJECT").expect("须指定 XGame 项目副本"));
    let asset_path = project.join(PILLAR_PREFAB);
    let asset_bytes = std::fs::read(&asset_path).unwrap();
    let mut app = prefab_app(
        EditorState::open(&project).unwrap(),
        Path::new(PILLAR_PREFAB),
    );
    let scene_path = app.state.path().unwrap().to_owned();
    let ctx = egui::Context::default();
    let now = Instant::now();
    let root = place_and_replay_prefab(
        &mut app,
        &ctx,
        now,
        [
            Transform::default(),
            Transform {
                position: [0.0, 1.2, 0.0],
                ..Default::default()
            },
            Transform {
                position: [0.0, 1.2, 0.0],
                scale: [0.6; 3],
                ..Default::default()
            },
        ],
    );
    click(&mut app, &ctx, now, "Save");
    assert_eq!(app.status.as_deref(), Some("Saved"));
    assert!(!app.state.is_dirty());
    let saved = load_world(&scene_path).unwrap();
    assert_eq!(saved, app.state.world().world_data());
    assert_eq!(std::fs::read(asset_path).unwrap(), asset_bytes);
    println!(
        "工具栏已保存 {}：实例根 {root}，位置 {PLACEMENT:?}，revision {}，实体数 {}",
        scene_path.display(),
        saved.revision,
        saved.entities.len()
    );
}

fn instance_root(world: &World, entity: EntityId) -> EntityId {
    let mut cursor = entity;
    loop {
        let key = world.key(cursor).expect("预制体实例成员应存在");
        let instance = world
            .get::<PrefabInstance>(key)
            .expect("所选实体应带实例来源");
        if instance.root {
            return cursor;
        }
        cursor = world.get::<Parent>(key).expect("非根成员应有父节点").entity;
    }
}

/// XGame 项目副本上的整树 Revert：工具栏按钮 → 保留实例 ID / 根摆放 / 外部父 → Save 落盘。
/// 与 MCP / JSON-RPC 三入口验收脚本共用同一份「资产已变更」的副本，保存结果逐字节对表。
#[test]
#[ignore = "会通过工具栏保存场景，须用 XGC_PREFAB_REVERT_PROJECT 指向 XGame 项目副本，XGC_PREFAB_REVERT_ENTITY 指定实例成员"]
fn toolbar_prefab_revert_native_project() {
    let project = PathBuf::from(
        std::env::var_os("XGC_PREFAB_REVERT_PROJECT").expect("须指定 XGame 项目副本"),
    );
    let entity = EntityId::from_raw(
        std::env::var("XGC_PREFAB_REVERT_ENTITY")
            .expect("须指定实例成员实体 ID")
            .parse()
            .expect("实例成员实体 ID 应为十进制"),
    );
    let asset_path = project.join(PILLAR_PREFAB);
    let asset_bytes = std::fs::read(&asset_path).unwrap();
    let mut state = EditorState::open(&project).unwrap();
    let scene_path = state.path().unwrap().to_owned();
    state.select(Some(entity));
    let before = state.world().world_data();
    let root = instance_root(state.world(), entity);
    let source = state
        .world()
        .get::<PrefabInstance>(state.world().key(entity).unwrap())
        .unwrap()
        .source
        .clone();
    let members: Vec<EntityId> = before
        .entities
        .iter()
        .filter(|data| {
            state
                .world()
                .key(data.id)
                .and_then(|key| state.world().get::<PrefabInstance>(key))
                .is_some_and(|instance| instance.source == source)
        })
        .map(|data| data.id)
        .collect();
    let next_before = before.next_id;
    let raw_fields = |data: &xgc_world::EntityData, component: xgc_world::ComponentId| {
        data.components
            .iter()
            .find(|item| item.component == component)
            .map(|item| item.fields.clone())
    };
    let root_before = before
        .entities
        .iter()
        .find(|data| data.id == root)
        .expect("实例根应存在于场景");
    let root_parent_before = raw_fields(root_before, Parent::ID);
    let root_transform_before = raw_fields(root_before, Transform::ID);
    let root_instance_before = raw_fields(root_before, PrefabInstance::ID);

    let mut app = EditorApp::new(state, Default::default());
    let ctx = egui::Context::default();
    let now = Instant::now();
    click(&mut app, &ctx, now, "Revert");
    assert!(
        app.status
            .as_deref()
            .is_some_and(|s| s.starts_with("Reverted ") && s.ends_with(" entities")),
        "Revert 状态异常：{:?}",
        app.status
    );
    let after = app.state.world().world_data();
    assert_ne!(after, before);
    // 已有成员按来源认回原 ID，原选中实体仍存在，选择保持不变。
    assert_eq!(
        app.state.selected(),
        Some(entity),
        "Revert 后原选中成员仍存在，选择不应跳走"
    );
    // 已有成员按来源认回原 ID；根保留放置位置与外部父节点。
    for id in &members {
        assert!(
            after.entities.iter().any(|data| data.id == *id),
            "Revert 丢失已有成员 {id}"
        );
    }
    let root_after = after
        .entities
        .iter()
        .find(|data| data.id == root)
        .expect("Revert 后实例根应保留原 ID");
    assert_eq!(
        raw_fields(root_after, Transform::ID),
        root_transform_before,
        "根应保留实例里的放置变换"
    );
    assert_eq!(
        raw_fields(root_after, Parent::ID),
        root_parent_before,
        "根应保留实例里的外部父节点"
    );
    assert_eq!(
        raw_fields(root_after, PrefabInstance::ID),
        root_instance_before,
        "根的来源标记应保持不变"
    );
    let new_members: Vec<_> = after
        .entities
        .iter()
        .filter(|data| !before.entities.iter().any(|old| old.id == data.id))
        .map(|data| data.id)
        .collect();
    for id in &new_members {
        assert!(
            id.raw() >= next_before,
            "新增成员 {id} 必须从旧水位 {next_before} 起领新 ID"
        );
    }
    assert_eq!(
        std::fs::read(&asset_path).unwrap(),
        asset_bytes,
        "Revert 不改资产"
    );

    let revision_before = before.revision;
    click(&mut app, &ctx, now, "Save");
    assert_eq!(app.status.as_deref(), Some("Saved"));
    assert!(!app.state.is_dirty());
    let saved = load_world(&scene_path).unwrap();
    assert_eq!(saved, app.state.world().world_data());
    assert_eq!(saved.revision, revision_before + 1);
    assert_eq!(
        saved.entities.iter().filter(|data| data.id == root).count(),
        1
    );
    println!(
        "工具栏 Revert 已保存 {}：根 {root}，保留成员 {}，新增成员 {:?}，revision {}，next_id {}",
        scene_path.display(),
        members.len(),
        new_members,
        saved.revision,
        saved.next_id
    );
}

#[test]
fn frame_clock_restart_without_a_draw_drops_elapsed_time() {
    let mut app = EditorApp::new(EditorState::new(World::new()), Default::default());
    let ctx = egui::Context::default();
    let start = Instant::now();
    app.state.play(Default::default()).unwrap();
    render(&mut app, &ctx, start, vec![]);
    app.state.stop();
    app.state.play(Default::default()).unwrap();
    render(&mut app, &ctx, start + Duration::from_secs(2), vec![]);
    assert_eq!(app.state.play_log.step, 0, "新一轮试玩补算了上次的时间");
}

#[test]
fn frame_clock_resume_after_manual_step_without_a_draw_stays_on_that_step() {
    let mut app = EditorApp::new(EditorState::new(World::new()), Default::default());
    let ctx = egui::Context::default();
    let start = Instant::now();
    app.state.play(Default::default()).unwrap();
    render(&mut app, &ctx, start, vec![]);
    app.state.pause();
    app.state.step().unwrap().unwrap();
    app.state.resume();
    render(&mut app, &ctx, start + Duration::from_secs(2), vec![]);
    assert_eq!(app.state.play_log.step, 1, "暂停单步被后续重绘重复推进");
}

#[test]
fn frame_clock_late_view_cannot_rewind_the_application_time() {
    let mut app = EditorApp::new(EditorState::new(World::new()), Default::default());
    let ctx = egui::Context::default();
    let start = Instant::now();
    let step = Duration::from_secs_f32(1. / 60.);
    app.state.play(Default::default()).unwrap();
    for now in [start, start + step, start, start + step] {
        render(&mut app, &ctx, now, vec![]);
    }
    assert_eq!(
        app.state.play_log.step, 1,
        "晚到的视口把同一时间段结算了两次"
    );
}
