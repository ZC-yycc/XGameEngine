//! 物理属性共用原字段命令。只读取景、切换形状和保存参数的边界分开核对。
use super::{text, unsaved::click, visible_text, EditorState, HierarchyUi, World};
use xgc_world::{PhysicsBody, Transform};

fn panel(body: PhysicsBody, pose: bool) -> HierarchyUi<'static> {
    let mut world = World::new();
    let key = if pose {
        world.spawn((
            body,
            Transform {
                scale: [-2., 3., 4.],
                ..Default::default()
            },
        ))
    } else {
        world.spawn((body,))
    };
    let id = world.entity(key);
    let mut ui = HierarchyUi::new(world, 1280);
    ui.app.state.select(id);
    ui.app.field_query = "physics.body".into();
    ui
}

fn body(state: &EditorState) -> &PhysicsBody {
    let w = state.world();
    w.get(w.key(state.selected().unwrap()).unwrap()).unwrap()
}

#[test]
fn shape_switch_preserves_unused_fields_and_uses_one_undo() {
    let original = PhysicsBody {
        radius: 1.25,
        half_height: 2.,
        ..Default::default()
    };
    let mut ui = panel(original.clone(), true);
    let screen = ui.frame(vec![]);
    text(&screen, "Auto box");
    text(&screen, "2 × 3 × 4 m");
    for hidden in ["Half extents (m)", "Radius (m)", "Half height (m)"] {
        assert!(visible_text(&screen, hidden).is_none());
    }
    click(&mut ui, "Auto box");
    click(&mut ui, "Capsule");
    let changed = ui.frame(vec![]);
    text(&changed, "Radius (m)");
    text(&changed, "Half height (m)");
    text(&changed, "2.5 × 6.5 × 2.5 m");
    assert_eq!(
        body(&ui.app.state),
        &PhysicsBody {
            shape: "capsule".into(),
            ..original.clone()
        }
    );
    ui.app.state.undo().unwrap();
    assert_eq!(body(&ui.app.state), &original);
    assert!(ui.app.state.can_redo() && !ui.app.state.can_undo());
    click(&mut ui, "Show Collider");
    assert!(ui.app.state.can_redo() && !ui.app.state.is_dirty());
}

#[test]
fn kinds_and_sensors_show_only_effective_fields() {
    let mut ui = panel(PhysicsBody::default(), true);
    ui.app.field_query = "physics".into();
    let screen = ui.frame(vec![]);
    text(&screen, "From density");
    text(&screen, "Gravity scale");
    text(&screen, "Physics material");
    click(&mut ui, "Dynamic");
    click(&mut ui, "Kinematic");
    assert_eq!(body(&ui.app.state).kind, "kinematic");
    let screen = ui.frame(vec![]);
    assert!(visible_text(&screen, "Mass (kg)").is_none());
    assert!(visible_text(&screen, "Gravity scale").is_none());
    click(&mut ui, "Overlap only");
    assert!(body(&ui.app.state).is_sensor);
    let screen = ui.frame(vec![]);
    text(&screen, "Overlap only");
    assert!(visible_text(&screen, "Friction").is_none());
    ui.app.state.undo().unwrap();
    ui.app.state.undo().unwrap();
    assert_eq!(body(&ui.app.state), &PhysicsBody::default());
}

#[test]
fn no_implicit_transform_or_repair_for_unknown_tokens() {
    let mut ui = panel(
        PhysicsBody {
            kind: "Dynamic".into(),
            shape: "box".into(),
            ..Default::default()
        },
        false,
    );
    let before = ui.app.state.world().world_data();
    let screen = ui.frame(vec![]);
    text(&screen, "Unknown type. Using dynamic.");
    text(&screen, "Unknown shape. Using auto box.");
    text(&screen, "Missing local transform");
    assert!(visible_text(&screen, "Frame Collider").is_none());
    assert_eq!(ui.app.state.world().world_data(), before);
    assert!(!ui.app.state.can_undo());
    click(&mut ui, "Add Local Transform");
    let world = ui.app.state.world();
    assert!(world.has::<Transform>(world.key(ui.app.state.selected().unwrap()).unwrap()));
    ui.app.state.undo().unwrap();
    assert_eq!(ui.app.state.world().world_data(), before);
}

#[test]
fn bad_dimensions_are_read_only_for_the_preview() {
    let mut ui = panel(
        PhysicsBody {
            shape: "cylinder".into(),
            radius: -1.,
            ..Default::default()
        },
        true,
    );
    let screen = ui.frame(vec![]);
    text(&screen, "Radius must be positive");
    assert!(visible_text(&screen, "Frame Collider").is_none());
    assert_eq!(body(&ui.app.state).radius, -1.);
    assert!(!ui.app.state.can_undo());
}

#[test]
fn play_reports_invalid_cylinder_before_building_it() {
    let mut ui = panel(
        PhysicsBody {
            shape: "cylinder".into(),
            radius: -1.,
            ..Default::default()
        },
        true,
    );
    let error = ui.app.state.play(Default::default()).unwrap_err();
    assert!(
        error.contains("Radius must be positive") && error.contains("#0"),
        "{error}"
    );
    assert!(!ui.app.state.is_playing() && !ui.app.state.can_undo());
}

#[test]
fn decreasing_a_radius_to_zero_keeps_the_last_valid_dimension() {
    let mut ui = panel(
        PhysicsBody {
            shape: "ball".into(),
            radius: 0.01,
            ..Default::default()
        },
        true,
    );
    ui.app.field_query = "radius".into();
    click(&mut ui, "0.01");
    let focus = ui.ctx.memory(|m| m.focused()).unwrap();
    ui.frame(vec![super::key(super::egui::Key::ArrowDown)]);
    assert_eq!(ui.ctx.memory(|m| m.focused()), Some(focus));
    assert_eq!(ui.app.status.as_deref(), Some("Radius must be positive"));
    assert_eq!(body(&ui.app.state).radius, 0.01);
    assert!(!ui.app.state.can_undo());
    ui.frame(vec![super::key(super::egui::Key::ArrowUp)]);
    assert_eq!(body(&ui.app.state).radius, 0.02);
    ui.app.state.undo().unwrap();
    assert!(ui.app.state.can_redo());
}

#[test]
#[ignore = "需要 GPU、XGC_SAVE_PROJECT 和 XGC_PHYSICS_OUTPUT。只修改内存草稿"]
fn collider_controls_at_three_widths() {
    use super::{
        egui,
        gpu::{frames, press},
        EditorApp, EntityId,
    };
    use crate::app::theme::{GOLD, GREEN};
    use std::path::PathBuf;
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let dir = PathBuf::from(std::env::var_os("XGC_PHYSICS_OUTPUT").unwrap());
    let edges = |out: &egui::FullOutput, color| {
        out.shapes
            .iter()
            .filter(|item| {
                matches!(&item.shape, egui::Shape::LineSegment { stroke, .. }
                if stroke.width == 1.25 && stroke.color == egui::epaint::ColorMode::Solid(color))
            })
            .count()
    };
    for width in [1280, 1440, 1920] {
        let shot = |name: &str| dir.join(format!("{name}-{width}.png"));
        let mut frame = frames(width);
        let mut state = EditorState::load(&root, false).unwrap();
        let before = state.world().world_data();
        state.select(Some(EntityId::from_raw(17)));
        let mut app = EditorApp::new(state, Default::default());
        app.field_query = "physics".into();
        frame(&mut app, vec![], None);
        let (screen, area) = frame(&mut app, vec![], None);
        assert_eq!(edges(&screen, GREEN), 0);
        text(&screen, "Sphere");
        press(width, &mut frame, &mut app, "Frame Collider", None);
        let (ball, canvas) = frame(&mut app, vec![], Some(&shot("ball")));
        assert_eq!(canvas, area);
        assert_eq!(edges(&ball, GREEN), 144);
        assert!(!app.state.is_dirty() && !app.state.can_undo());
        press(width, &mut frame, &mut app, "Sphere", None);
        press(
            width,
            &mut frame,
            &mut app,
            "Capsule",
            Some(&shot("choices")),
        );
        assert_eq!(body(&app.state).shape, "capsule");
        press(width, &mut frame, &mut app, "Frame Collider", None);
        let (capsule, canvas) = frame(&mut app, vec![], Some(&shot("capsule")));
        assert_eq!(canvas, area);
        assert!(edges(&capsule, GREEN) > 144);
        let focus = text(&capsule, "Frame Collider");
        for _ in 0..4 {
            let (screen, canvas) = frame(&mut app, vec![], None);
            assert_eq!(text(&screen, "Frame Collider"), focus);
            assert_eq!(canvas, area);
        }
        press(width, &mut frame, &mut app, "Overlap only", None);
        let (sensor, _) = frame(&mut app, vec![], Some(&shot("sensor")));
        assert_eq!(edges(&sensor, GOLD), edges(&capsule, GREEN));
        assert_eq!(edges(&sensor, GREEN), 0);
        // 取景后工具栏可能仅显示图标。这里操作属性面板，暂停碰撞用例另验工具栏。
        press(width, &mut frame, &mut app, "Show Collider", None);
        let (hide, canvas) = frame(&mut app, vec![], None);
        assert_eq!(canvas, area);
        assert!(!app.show_collision);
        assert_eq!(edges(&hide, GOLD), 0);
        assert_eq!(edges(&hide, GREEN), 0);
        app.state.undo().unwrap();
        app.state.undo().unwrap();
        assert_eq!(app.state.world().world_data(), before);
        for (id, label, name) in [
            (21, "Cylinder", "cylinder"),
            (15, "Auto box", "child"),
            (12, "Box", "ground"),
        ] {
            app.state.select(Some(EntityId::from_raw(id)));
            press(width, &mut frame, &mut app, "Frame Collider", None);
            let (screen, canvas) = frame(&mut app, vec![], Some(&shot(name)));
            text(&screen, label);
            if id == 15 {
                text(&screen, "0.48 × 0.48 × 0.48 m");
            }
            assert_eq!(canvas, area);
            if id == 21 {
                assert!(edges(&screen, GREEN) > 12);
            } else {
                assert_eq!(edges(&screen, GREEN), 12);
            }
        }
        assert!(app.state.can_redo() && !app.state.is_dirty());
        assert_eq!(app.state.world().world_data(), before);
        let mut state = EditorState::load(&root, false).unwrap();
        state.open_scene("scenes/character.json").unwrap();
        state.select(Some(EntityId::from_raw(4)));
        app.state = state;
        app.reset_asset_renderer();
        app.field_query = "collision".into();
        press(width, &mut frame, &mut app, "Frame Collider", None);
        let (screen, _) = frame(&mut app, vec![], Some(&shot("trigger")));
        text(&screen, "Overlap only");
        assert_eq!(edges(&screen, GOLD), 12);
        assert!(!app.state.is_dirty());
    }
}

#[test]
fn show_size_without_float_noise_and_keep_valid_capsule_zero() {
    let mut ui = panel(
        PhysicsBody {
            shape: "capsule".into(),
            radius: 0.8 * 0.3,
            half_height: 0.,
            ..Default::default()
        },
        true,
    );
    let screen = ui.frame(vec![]);
    text(&screen, "0.48 × 0.48 × 0.48 m");
    text(&screen, "Frame Collider");
    assert!(!ui.app.state.is_dirty());
    ui.app.state.play(Default::default()).unwrap();
    let play = ui.frame(vec![]);
    assert!(visible_text(&play, "Frame Collider").is_none());
    assert!(visible_text(&play, "Actual size").is_none());
    ui.app.state.stop();
    assert!(!ui.app.state.is_dirty());
}

#[test]
fn paused_collision_retains_staying_pairs_and_limits_selection_to_play() {
    let mut world = World::new();
    let trigger = world.spawn((
        Transform::default(),
        PhysicsBody {
            kind: "static".into(),
            is_sensor: true,
            ..Default::default()
        },
    ));
    let body = world.spawn((Transform::default(), PhysicsBody::default()));
    let first = world.entity(trigger).unwrap();
    let second = world.entity(body).unwrap();
    let mut ui = HierarchyUi::new(world, 1440);
    ui.app.state.select(Some(first));
    let before = ui.app.state.world().world_data();
    ui.app.state.play(Default::default()).unwrap();
    ui.app.state.pause();
    ui.app.show_collision = true;
    text(&ui.frame(vec![]), "Step to sample collisions");
    for step in 1..=2 {
        ui.app.state.step().unwrap();
        let screen = ui.frame(vec![]);
        text(&screen, &format!("Physics step {step}"));
        text(&screen, "Overlaps  1");
        assert_eq!(
            ui.app.state.world().collision_events().is_empty(),
            step == 2
        );
    }
    click(&mut ui, &format!("Select #{second}"));
    assert_eq!(ui.app.state.selected(), Some(second));
    text(&ui.frame(vec![]), "Overlaps  1");
    ui.app.state.stop();
    assert_eq!(ui.app.state.selected(), Some(first));
    assert_eq!(ui.app.state.world().world_data(), before);
    assert!(!ui.app.state.is_dirty() && !ui.app.state.can_undo());
}

#[test]
#[ignore = "读取 XGC_SAVE_PROJECT 的角色场景，三档 GPU 只修改内存副本"]
fn paused_collision_character_enters_stays_and_leaves_the_trigger() {
    use super::{
        egui,
        game::pixels,
        gpu::{frames_at, press},
        EditorApp, EntityId,
    };
    use crate::app::theme::{GOLD, GREEN};
    use std::path::PathBuf;
    use xgc_reflect::Component;
    use xgc_world::{ComponentData, Script, Velocity};
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let dir = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    let mut data = xgc_store::load_world(&root.join("scenes/character.json")).unwrap();
    let zone = EntityId::from_raw(4);
    let player = EntityId::from_raw(5);
    // 单独构造内存世界，沿用角色与触发器原尺寸和姿态，用固定速度替代设备输入。
    for e in &mut data.entities {
        e.components.retain(|c| c.component != Script::ID);
        if e.id == player {
            e.components.push(ComponentData::from_component(&Velocity {
                linear: [6., 0., 0.],
            }));
        }
    }
    let edges = |out: &egui::FullOutput, color| {
        out.shapes
            .iter()
            .filter(|item| {
                matches!(&item.shape, egui::Shape::LineSegment { stroke, .. }
                if stroke.width == 1.25 && stroke.color == egui::epaint::ColorMode::Solid(color))
            })
            .count()
    };
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let mut world = World::new();
        world.restore_world_data(&data).unwrap();
        let before = world.world_data();
        let shot = |name: &str| dir.join(format!("{name}-{width}.png"));
        let time = std::time::Instant::now();
        let mut frame = frames_at(width, height, || time);
        let mut app = EditorApp::new(EditorState::new(world), Default::default());
        app.state.select(Some(zone));
        for label in ["Window", "Game", "Play", "Pause"] {
            press(width, &mut frame, &mut app, label, None);
        }
        assert!(app.state.is_paused());
        press(width, &mut frame, &mut app, "Collision", None);
        let (pending, _) = frame(&mut app, vec![], Some(&shot("before")));
        text(&pending, "Step to sample collisions");
        let mut entered = false;
        let mut stayed = false;
        let mut left = false;
        for step in 1..=35 {
            app.state.step().unwrap();
            let edge = app
                .state
                .world()
                .collision_events()
                .iter()
                .find(|e| e.entity == zone && e.other == player)
                .map(|e| e.enter);
            let (tag, count) = match edge {
                Some(true) => {
                    entered = true;
                    ("enter", 1)
                }
                Some(false) => {
                    left = true;
                    ("leave", 0)
                }
                None if entered && !stayed => {
                    stayed = true;
                    ("stay", 1)
                }
                None if step == 1 => ("clear", 0),
                _ => continue,
            };
            let (screen, _) = frame(&mut app, vec![], Some(&shot(tag)));
            text(&screen, &format!("Physics step {step}"));
            text(&screen, &format!("Overlaps  {count}"));
            assert_eq!(edges(&screen, GOLD), 12);
            assert_eq!(edges(&screen, GREEN) > 0, count > 0);
            println!(
                "{width} {tag} step {step} green edges {}",
                edges(&screen, GREEN)
            );
            if tag == "stay" {
                let game = pixels(&app);
                let hash = app.state.world().state_hash();
                press(width, &mut frame, &mut app, "Collision", None);
                let (hidden, _) = frame(&mut app, vec![], Some(&shot("hidden")));
                assert_eq!(edges(&hidden, GOLD) + edges(&hidden, GREEN), 0);
                assert!(game == pixels(&app));
                assert_eq!(app.state.world().state_hash(), hash);
                press(width, &mut frame, &mut app, "Collision", None);
                press(width, &mut frame, &mut app, "Select #5", None);
                assert_eq!(app.state.selected(), Some(player));
                press(
                    width,
                    &mut frame,
                    &mut app,
                    "Select #4",
                    Some(&shot("player")),
                );
                assert_eq!(app.state.selected(), Some(zone));
            }
            if left {
                break;
            }
        }
        assert!(entered && stayed && left);
        press(width, &mut frame, &mut app, "Stop", None);
        assert_eq!(app.state.selected(), Some(zone));
        assert_eq!(app.state.world().world_data(), before);
        assert!(!app.state.is_dirty() && !app.state.can_undo());
    }
}
