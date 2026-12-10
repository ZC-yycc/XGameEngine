//! 用 egui 事件走工具栏，回归真实按钮的状态转换。

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use xgc_base::EntityId;
use xgc_store::{load_world, save_prefab, PrefabDefinition};
use xgc_world::{GlobalTransform, Name, Parent, PrefabInstance, Transform, Velocity, World};

use super::{egui, EditorApp};
use crate::EditorState;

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
            egui::CentralPanel::default().show(ctx, |ui| app.toolbar(ui));
            app.tick_play(ctx, now, None);
        },
    )
}

fn click(app: &mut EditorApp, ctx: &egui::Context, now: Instant, label: &str) {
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
    assert!(app.last_play_update.is_none());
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

struct PrefabFile(PathBuf);

impl PrefabFile {
    fn save(label: &str, asset: &World) -> Self {
        let path = std::env::temp_dir().join(format!(
            "xgc_toolbar_prefab_{}_{label}.prefab.json",
            std::process::id()
        ));
        save_prefab(
            &path,
            &PrefabDefinition::Flat {
                world: asset.world_data(),
            },
        )
        .unwrap();
        Self(path)
    }
}

impl Drop for PrefabFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn prefab_app(state: EditorState, path: &Path) -> EditorApp<'static> {
    let mut app = EditorApp::new(state, Default::default());
    app.prefab_path = path.to_str().unwrap().to_owned();
    app.prefab_position = PLACEMENT;
    app
}

fn place_and_replay_prefab(
    app: &mut EditorApp,
    ctx: &egui::Context,
    now: Instant,
    [root_local, child_local, grandchild_local]: [Transform; 3],
) -> EntityId {
    let before = app.state.world().world_data();
    click(app, ctx, now, "Prefab");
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
    let prefab = PrefabFile::save("tree", &asset);
    let mut app = prefab_app(EditorState::demo(), &prefab.0);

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
    let prefab = PrefabFile::save("missing_transform", &asset);
    let mut app = prefab_app(EditorState::demo(), &prefab.0);
    let ctx = egui::Context::default();
    let now = Instant::now();
    let before = app.state.world().world_data();
    let selected = app.state.entities()[0].id;
    app.state.select(Some(selected));

    click(&mut app, &ctx, now, "Prefab");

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
#[ignore = "会通过工具栏保存场景，须用 XGC_PREFAB_EDIT_PROJECT 指向迁出项目副本"]
fn toolbar_prefab_edit_migrated_project() {
    let project =
        PathBuf::from(std::env::var_os("XGC_PREFAB_EDIT_PROJECT").expect("须指定真实迁出项目副本"));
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
    assert_eq!(app.status.as_deref(), Some("已保存"));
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
