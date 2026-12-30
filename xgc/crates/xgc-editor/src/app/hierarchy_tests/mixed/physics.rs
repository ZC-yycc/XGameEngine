//! 刚体共有字段必须对每个目标都有效，不能把不参与模拟的隐藏参数一并改掉。
use super::{click, egui, group, id, static_project, text, visible_text, EditorState, HierarchyUi};
use xgc_world::PhysicsBody;

fn body(state: &EditorState, n: u64) -> &PhysicsBody {
    let world = state.world();
    world.get(world.key(id(n)).unwrap()).unwrap()
}

fn query(ui: &mut HierarchyUi<'_>, name: &str) {
    click(ui, "Search common properties");
    ui.frame(vec![egui::Event::Text(name.to_lowercase())]);
    click(ui, name);
    ui.frame(vec![]);
}

#[test]
fn inspector_mixed_physics_material_edits_allow_undo_and_reopen() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    group(&mut ui, 13, 14);
    let original = ui.app.state.world().world_data();
    let old = body(&ui.app.state, 13).clone();
    query(&mut ui, "Friction");
    let screen = ui.frame(vec![]);
    assert!(
        visible_text(&screen, "Compare only").is_none(),
        "两个实体都有有效摩擦系数，应能一起修改"
    );
    text(&screen, "Reset Field");
    text(&screen, "Edit from #13");
    assert!(!ui.app.state.can_undo());
    click(&mut ui, "Reset Field");
    assert!(!ui.app.state.can_undo());
    assert_eq!(body(&ui.app.state, 13), &old);
    click(&mut ui, "0.50");
    ui.frame(vec![super::key(egui::Key::ArrowUp)]);
    ui.frame(vec![super::key(egui::Key::Enter)]);
    let expected = PhysicsBody {
        friction: 0.51,
        ..old.clone()
    };
    for n in [13, 14] {
        assert_eq!(body(&ui.app.state, n), &expected);
    }
    assert_eq!(body(&ui.app.state, 15).friction, 0.5);
    click(&mut ui, "Undo");
    assert!(ui.app.state.world().world_data() == original);
    assert!(!ui.app.state.can_undo());
    click(&mut ui, "Redo");
    click(&mut ui, "Save");
    let reopened = EditorState::open(&tmp.0).unwrap();
    for n in [13, 14] {
        assert_eq!(body(&reopened, n), &expected);
    }
}

fn two_bodies(a: PhysicsBody, b: PhysicsBody) -> HierarchyUi<'static> {
    let mut world = super::World::new();
    let mut add = |name, body: PhysicsBody| {
        let key = world.spawn((
            super::super::name(name),
            body,
            xgc_world::Transform::default(),
        ));
        world.entity(key).unwrap().raw()
    };
    let (a, b) = (add("Solid", a), add("Other", b));
    let mut ui = HierarchyUi::new(world, 1280);
    group(&mut ui, a, b);
    ui
}

#[test]
fn inspector_mixed_physics_hidden_items_keep_selection_but_lose_outline() {
    let mut ui = two_bodies(PhysicsBody::default(), PhysicsBody::default());
    let ids = ui.app.state.group().to_vec();
    assert_eq!(ui.app.collider_selection().collect::<Vec<_>>(), ids);
    for (name, visible) in [
        ("Other", &ids[..1]),
        ("Solid", &ids[..0]),
        ("Other", &ids[1..]),
        ("Solid", &ids[..]),
    ] {
        super::super::visibility::toggle(&mut ui, name, false);
        assert_eq!(ui.app.collider_selection().collect::<Vec<_>>(), visible);
        assert_eq!(ui.app.state.group(), ids);
        assert!(!ui.app.state.is_dirty() && !ui.app.state.can_undo());
    }
}

#[test]
fn inspector_mixed_physics_inactive_values_stay_read_only_in_either_order() {
    let active = PhysicsBody {
        shape: "ball".into(),
        radius: 0.7,
        mass: 1.25,
        friction: 0.7,
        ..Default::default()
    };
    let other = PhysicsBody {
        kind: "static".into(),
        is_sensor: true,
        ..Default::default()
    };
    for reverse in [false, true] {
        for field in ["Friction", "Mass (kg)", "Radius (m)"] {
            let mut ui = if reverse {
                two_bodies(other.clone(), active.clone())
            } else {
                two_bodies(active.clone(), other.clone())
            };
            let before = ui.app.state.world().world_data();
            let ignored = ui.app.state.group()[usize::from(!reverse)];
            query(&mut ui, field);
            let screen = ui.frame(vec![]);
            text(&screen, &format!("Inactive on #{ignored}"));
            let reason = match field {
                "Friction" => "Select non-trigger colliders.",
                "Mass (kg)" => "Select dynamic bodies.",
                _ => "Select spheres, capsules or cylinders.",
            };
            text(&screen, reason);
            assert!(visible_text(&screen, "Reset Field").is_none());
            for id in ui.app.state.group() {
                assert!(visible_text(&screen, &format!("Use #{id}")).is_none());
            }
            assert!(ui.app.state.world().world_data() == before);
            assert!(!ui.app.state.can_undo() && !ui.app.state.is_dirty());
        }
    }
}

#[test]
fn inspector_mixed_physics_shape_rejects_invalid_target_then_retries() {
    let mut ui = two_bodies(
        PhysicsBody {
            radius: 1.25,
            ..Default::default()
        },
        PhysicsBody {
            radius: -1.,
            ..Default::default()
        },
    );
    let ids = ui.app.state.group().to_vec();
    let original = ui.app.state.world().world_data();
    query(&mut ui, "Shape");
    click(&mut ui, "Auto box");
    click(&mut ui, "Sphere");
    assert_eq!(
        ui.app.status.as_deref(),
        Some(format!("#{}: Radius must be positive", ids[1]).as_str())
    );
    assert!(!ui.app.state.can_undo() && !ui.app.state.is_dirty());
    assert!(ui.app.state.world().world_data() == original);
    click(&mut ui, "Auto box");
    click(&mut ui, "Box");
    for (id, r) in ids.into_iter().zip([1.25, -1.]) {
        let b = body(&ui.app.state, id.raw());
        assert_eq!(b.shape, "cuboid");
        assert_eq!(b.radius, r);
    }
    click(&mut ui, "Undo");
    assert!(!ui.app.state.can_undo() && !ui.app.state.is_dirty());
    assert!(ui.app.state.world().world_data() == original);
}

#[test]
fn inspector_mixed_physics_capsule_zero_cannot_break_a_cylinder() {
    let mut ui = two_bodies(
        PhysicsBody {
            shape: "capsule".into(),
            half_height: 0.,
            ..Default::default()
        },
        PhysicsBody {
            shape: "cylinder".into(),
            half_height: 1.,
            ..Default::default()
        },
    );
    let ids = ui.app.state.group().to_vec();
    let before = ui.app.state.world().world_data();
    query(&mut ui, "Half height (m)");
    click(&mut ui, &format!("Use #{}", ids[0]));
    assert_eq!(
        ui.app.status.as_deref(),
        Some(format!("#{}: Half height must be positive", ids[1]).as_str())
    );
    assert!(ui.app.state.world().world_data() == before && !ui.app.state.can_undo());
    click(&mut ui, "Reset Field");
    for id in ids {
        assert_eq!(body(&ui.app.state, id.raw()).half_height, 0.5);
    }
    click(&mut ui, "Undo");
    assert!(ui.app.state.world().world_data() == before);
}

#[test]
fn inspector_mixed_physics_type_trigger_and_invalid_material_sources() {
    let mut ui = two_bodies(
        PhysicsBody {
            kind: "static".into(),
            ..Default::default()
        },
        PhysicsBody {
            kind: "kinematic".into(),
            ..Default::default()
        },
    );
    let ids = ui.app.state.group().to_vec();
    query(&mut ui, "Type");
    click(&mut ui, "Static");
    click(&mut ui, "Dynamic");
    for id in ids {
        assert_eq!(body(&ui.app.state, id.raw()).kind, "dynamic");
    }
    click(&mut ui, "Undo");
    assert!(!ui.app.state.can_undo());
    let mut ui = two_bodies(PhysicsBody::default(), PhysicsBody::default());
    query(&mut ui, "Trigger");
    click(&mut ui, "Overlap only");
    for id in ui.app.state.group() {
        assert!(body(&ui.app.state, id.raw()).is_sensor);
    }
    click(&mut ui, "Undo");
    assert!(!ui.app.state.can_undo());
    let mut ui = two_bodies(
        PhysicsBody {
            restitution: 1.5,
            ..Default::default()
        },
        PhysicsBody::default(),
    );
    let first = ui.app.state.group()[0];
    let before = ui.app.state.world().world_data();
    query(&mut ui, "Restitution");
    click(&mut ui, &format!("Use #{first}"));
    assert!(ui.app.state.world().world_data() == before && !ui.app.state.can_undo());
    assert!(ui.app.status.as_deref().unwrap().contains("Restitution"));
}

#[test]
fn inspector_mixed_physics_gravity_drives_play_copy_and_stop_restores_group() {
    let mut world = super::World::new();
    let ids = [0., 1.].map(|scale| {
        let t = xgc_world::Transform {
            position: [scale * 5., 10., 0.],
            ..Default::default()
        };
        let k = world.spawn((
            super::super::name("Crate"),
            t,
            xgc_world::GlobalTransform::from_local(&t),
            PhysicsBody {
                gravity_scale: scale,
                ..Default::default()
            },
        ));
        world.entity(k).unwrap()
    });
    let mut ui = HierarchyUi::new(world, 1280);
    group(&mut ui, ids[0].raw(), ids[1].raw());
    let run = |state: &mut EditorState| {
        let snapshot = state.world().world_data();
        state.play(Default::default()).unwrap();
        state.pause();
        assert!(state.group().is_empty());
        for _ in 0..10 {
            assert!(state.step().unwrap().is_some());
        }
        assert_eq!(state.play_log.step, 10);
        let y = ids.map(|id| super::local(state, id.raw())[1]);
        state.stop();
        assert!(state.world().world_data() == snapshot);
        assert_eq!(state.group(), ids);
        y
    };
    let before = run(&mut ui.app.state);
    assert_eq!(before[0], 10.);
    assert!(before[1] < 9.95, "{before:?}");
    query(&mut ui, "Gravity scale");
    click(&mut ui, &format!("Use #{}", ids[0]));
    let after = run(&mut ui.app.state);
    eprintln!("Gravity scale, step 10: {before:?} -> {after:?}");
    assert_eq!(after, [10., 10.]);
    click(&mut ui, "Undo");
    assert_eq!(run(&mut ui.app.state), before);
    assert!(!ui.app.state.can_undo() && !ui.app.state.is_dirty());
}

#[test]
fn inspector_mixed_physics_extents_change_only_one_axis_and_reject_zero() {
    let mut ui = two_bodies(
        PhysicsBody {
            shape: "cuboid".into(),
            half_extents: [0.01, 2., 3.],
            ..Default::default()
        },
        PhysicsBody {
            shape: "cuboid".into(),
            half_extents: [4., 5., 6.],
            ..Default::default()
        },
    );
    let ids = ui.app.state.group().to_vec();
    let before = ui.app.state.world().world_data();
    query(&mut ui, "Half extents (m)");
    click(&mut ui, "0.01");
    ui.frame(vec![super::key(egui::Key::ArrowDown)]);
    assert!(ui
        .app
        .status
        .as_deref()
        .unwrap()
        .contains("Half extents must be positive"));
    assert!(!ui.app.state.can_undo() && ui.app.state.world().world_data() == before);
    ui.frame(vec![super::key(egui::Key::ArrowUp)]);
    ui.frame(vec![super::key(egui::Key::Enter)]);
    assert_eq!(
        body(&ui.app.state, ids[0].raw()).half_extents,
        [0.02, 2., 3.]
    );
    assert_eq!(
        body(&ui.app.state, ids[1].raw()).half_extents,
        [0.02, 5., 6.]
    );
    click(&mut ui, "Undo");
    assert!(ui.app.state.world().world_data() == before);
}

#[test]
fn inspector_mixed_physics_dormant_values_and_unknown_types_do_not_spread() {
    for (first, second, label, action, why) in [
        (
            PhysicsBody {
                kind: "Dynamic".into(),
                ..Default::default()
            },
            PhysicsBody::default(),
            "Type",
            "Use #0",
            "known body type",
        ),
        (
            PhysicsBody {
                shape: "Box".into(),
                ..Default::default()
            },
            PhysicsBody::default(),
            "Shape",
            "Use #0",
            "known shape",
        ),
        (
            PhysicsBody::default(),
            PhysicsBody {
                kind: "static".into(),
                mass: -1.,
                ..Default::default()
            },
            "Type",
            "Use #0",
            "Mass",
        ),
        (
            PhysicsBody::default(),
            PhysicsBody {
                is_sensor: true,
                friction: -1.,
                ..Default::default()
            },
            "Trigger",
            "Use #0",
            "Friction",
        ),
    ] {
        let mut ui = two_bodies(first, second);
        let before = ui.app.state.world().world_data();
        query(&mut ui, label);
        click(&mut ui, action);
        let message = ui.app.status.as_deref().unwrap();
        assert!(message.contains(why), "{message}");
        assert!(ui.app.state.world().world_data() == before && !ui.app.state.can_undo());
    }
}

#[test]
#[ignore = "需要 GPU、XGC_SAVE_PROJECT 和 XGC_WINDOWS_OUTPUT，仅读取 XGame"]
fn inspector_mixed_physics_at_three_widths() {
    use super::super::{
        gpu::{frames_at, pointer, press},
        EditorApp,
    };
    use crate::app::theme::{GOLD, GREEN};
    use std::{path::PathBuf, time::Instant};
    fn extend(
        frame: &mut impl FnMut(
            &mut EditorApp<'_>,
            Vec<egui::Event>,
            Option<&std::path::Path>,
        ) -> (egui::FullOutput, egui::Rect),
        app: &mut EditorApp<'_>,
        n: u64,
    ) {
        let pos = text(&frame(app, vec![], None).0, &format!("#{n}"));
        frame(app, vec![egui::Event::PointerMoved(pos)], None);
        for pressed in [true, false] {
            frame(
                app,
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers {
                        ctrl: true,
                        command: true,
                        ..Default::default()
                    },
                }],
                None,
            );
        }
    }

    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let shot = |tag: &str| out.join(format!("body-{tag}-{w}.png"));
        let mut app = EditorApp::new(EditorState::load(&root, false).unwrap(), Default::default());
        let mut frame = frames_at(w, h, Instant::now);
        let original = app.state.world().world_data();
        frame(&mut app, vec![], None);
        let mut select = |n: u64, query: &str, field: &str, tag: &str| {
            // 展开字段后右栏也有一行同名编号。点击层级名称，并在扩选前确认单选。
            press(w, &mut frame, &mut app, "Ground", None);
            assert_eq!(app.state.selected(), Some(id(12)));
            extend(&mut frame, &mut app, n);
            assert_eq!(app.state.group(), &[id(12), id(n)]);
            press(w, &mut frame, &mut app, "Search common properties", None);
            frame(&mut app, vec![egui::Event::Text(query.into())], None);
            press(w, &mut frame, &mut app, field, None);
            frame(&mut app, vec![], Some(&shot(tag))).0
        };
        let blocked = select(14, "half extents", "Half extents (m)", "inactive");
        text(&blocked, "Inactive on #14");
        assert!(visible_text(&blocked, "Reset Field").is_none());
        let screen = select(13, "friction", "Friction", "mixed");
        text(&screen, "Mixed");
        text(&screen, "Use #12");
        assert!(!app.state.can_undo());
        let other = body(&app.state, 13).clone();
        press(w, &mut frame, &mut app, "Use #12", None);
        let screen = frame(&mut app, vec![], Some(&shot("same"))).0;
        assert_eq!(
            body(&app.state, 13),
            &PhysicsBody {
                friction: 0.7,
                ..other
            }
        );
        assert!(visible_text(&screen, "Use #12").is_none());
        press(w, &mut frame, &mut app, "Undo", None);
        assert!(app.state.world().world_data() == original);
        press(w, &mut frame, &mut app, "Reset Field", None);
        frame(&mut app, vec![], Some(&shot("reset")));
        for n in [12, 13] {
            assert_eq!(body(&app.state, n).friction, 0.5);
        }
        press(w, &mut frame, &mut app, "Undo", None);
        frame(&mut app, vec![], Some(&shot("undo")));
        assert!(app.state.world().world_data() == original);
        assert!(!app.state.is_dirty());
        let edges = |screen: &egui::FullOutput, color| {
            screen
                .shapes
                .iter()
                .filter(|s| {
                    matches!(&s.shape, egui::Shape::LineSegment { stroke, .. }
                if stroke.width == 1.25 && stroke.color == egui::epaint::ColorMode::Solid(color))
                })
                .count()
        };
        press(w, &mut frame, &mut app, "#18", None);
        extend(&mut frame, &mut app, 19);
        assert_eq!(app.state.group(), &[id(18), id(19)]);
        // 两只箱子在初始视野上方。先点 Scene 的 Frame Selection，再按实际投影核对线框。
        let (_, rect) = frame(&mut app, vec![], None);
        let focus = rect.right_top() - egui::vec2(50., 19.);
        frame(&mut app, vec![egui::Event::PointerMoved(focus)], None);
        for down in [true, false] {
            frame(&mut app, vec![pointer(focus, down)], None);
        }
        frame(&mut app, vec![], None);
        for enabled in [true, false] {
            let (screen, rect) = frame(&mut app, vec![], None);
            // 窄视口在最大化与取景按钮左侧只显示碰撞体图标。
            let pos = visible_text(&screen, "Collision")
                .unwrap_or_else(|| egui::pos2(rect.right() - 82., text(&screen, "View").y));
            frame(&mut app, vec![egui::Event::PointerMoved(pos)], None);
            frame(&mut app, vec![pointer(pos, true)], None);
            frame(&mut app, vec![pointer(pos, false)], None);
            let screen = frame(
                &mut app,
                vec![],
                Some(&shot(if enabled { "solid" } else { "off" })),
            )
            .0;
            assert_eq!(app.show_collision, enabled, "多选碰撞开关 {pos:?}");
            assert_eq!(edges(&screen, GREEN), if enabled { 24 } else { 0 });
            assert_eq!(edges(&screen, GOLD), 0);
        }
        press(w, &mut frame, &mut app, "Search common properties", None);
        frame(&mut app, vec![egui::Event::Text("trigger".into())], None);
        press(w, &mut frame, &mut app, "Trigger", None);
        press(w, &mut frame, &mut app, "Overlap only", None);
        let screen = frame(&mut app, vec![], Some(&shot("trigger"))).0;
        assert_eq!(edges(&screen, GREEN), 0);
        assert_eq!(edges(&screen, GOLD), 24);
        press(w, &mut frame, &mut app, "Undo", None);
        let screen = frame(&mut app, vec![], Some(&shot("restored"))).0;
        assert_eq!(edges(&screen, GREEN), 24);
        assert!(app.state.world().world_data() == original && !app.state.is_dirty());
    }
}
