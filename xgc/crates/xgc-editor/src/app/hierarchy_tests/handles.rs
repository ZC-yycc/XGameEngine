//! 真实工具栏、场景相机、选中分支和拖动手势共用工作区入口。
use super::{egui, text, EditorState, HierarchyUi};

#[test]
fn handle_drag_toolbar_distinguishes_world_local_pivot_and_center() {
    for width in [1280, 1440, 1920] {
        let mut ui = HierarchyUi::with_state(EditorState::demo(), width);
        for (choice, expected) in [
            ("World", "Local"),
            ("Pivot", "Center"),
            ("Center", "Pivot"),
            ("Local", "World"),
        ] {
            let p = text(&ui.frame(vec![]), choice);
            let before = ui.app.state.world().world_data();
            ui.frame(vec![egui::Event::PointerMoved(p)]);
            for pressed in [true, false] {
                ui.frame(vec![super::gpu::pointer(p, pressed)]);
            }
            let result = text(&ui.frame(vec![]), expected);
            assert!(result.x < width as f32);
            assert_eq!(ui.app.state.world().world_data(), before);
        }
    }
}

fn tap(k: egui::Key) -> Vec<egui::Event> {
    let mut up = super::key(k);
    if let egui::Event::Key { pressed, .. } = &mut up {
        *pressed = false;
    }
    vec![super::key(k), up]
}

fn x_axis(out: &egui::FullOutput) -> [egui::Pos2; 2] {
    out.shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::Shape::LineSegment { points, stroke }
                if stroke.color == egui::epaint::ColorMode::Solid(super::super::theme::AXES[0])
                    && stroke.width == 2.5 =>
            {
                Some(*points)
            }
            _ => None,
        })
        .expect("需要选中对象的 X 手柄")
}

fn readout(out: &egui::FullOutput) -> &str {
    out.shapes
        .iter()
        .find_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text().contains("Esc to cancel") => {
                assert!(s
                    .clip_rect
                    .contains_rect(t.galley.rect.translate(t.pos.to_vec2())));
                Some(t.galley.text())
            }
            _ => None,
        })
        .expect("拖动时要能读到累计量")
}

fn branch_center(app: &mut super::EditorApp<'_>) -> [f32; 3] {
    let ids = app.tree.branch(&app.state, app.state.selected().unwrap());
    app.viewport
        .as_mut()
        .unwrap()
        .renderer
        .selection_bounds(app.state.world(), &ids)
        .unwrap()
        .unwrap()
        .center()
}

fn close(a: [f32; 3], b: [f32; 3]) {
    assert!((0..3).all(|i| (a[i] - b[i]).abs() < 1e-4), "{a:?} != {b:?}");
}

#[test]
#[ignore = "读取 XGC_FOCUS_PROJECT，使用真实 GPU 逐帧核对场景变换"]
fn handle_drag_branch_coordinates_rotation_cancel_and_scale() {
    use super::{
        gpu::{frames_at, pointer, press},
        EditorApp, EntityId,
    };
    use egui::{Event::PointerMoved, Key};
    let root = std::path::PathBuf::from(std::env::var_os("XGC_FOCUS_PROJECT").unwrap());
    let dir = std::path::PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let shot = |tag: &str| dir.join(format!("{tag}-{w}.png"));
        let mut frame = frames_at(w, h, std::time::Instant::now);
        let mut app = EditorApp::new(EditorState::load(&root, false).unwrap(), Default::default());
        let parent = EntityId::from_raw(13);
        let child = EntityId::from_raw(14);
        let leaf = EntityId::from_raw(15);
        let baseline = app.state.world().world_data();
        app.state.rotate_entity(parent, [0., 0., 1.], 90.).unwrap();
        app.state.select(Some(child));
        let before = app.state.world().world_data();
        let point = app.state.entity_position(child).unwrap();
        let top = app.state.entity_position(leaf).unwrap();
        frame(&mut app, vec![], None);
        frame(&mut app, tap(Key::F), None);
        press(w, &mut frame, &mut app, "World", None);
        let (out, rect) = frame(&mut app, vec![], Some(&shot("axes")));
        let [a, b] = x_axis(&out);
        assert!(b.y < a.y);
        let view = app.orbit.view(app.viewport.as_ref().unwrap().size).0;
        let units = app.orbit.handle_length(view, point, rect.height());
        let start = a.lerp(b, 0.7);
        let end = start + (b - a) * (0.5 / units);
        frame(&mut app, vec![PointerMoved(start)], None);
        frame(&mut app, vec![pointer(start, true)], None);
        frame(&mut app, vec![PointerMoved(end)], None);
        let (out, _) = frame(&mut app, vec![], Some(&shot("local")));
        let msg = readout(&out);
        assert!(msg.contains("Local X") && msg.contains("+0.500 m"), "{msg}");
        assert_eq!(app.state.world().world_data(), before);
        frame(&mut app, vec![pointer(end, false)], None);
        close(
            app.state.entity_position(child).unwrap(),
            [point[0], point[1] + 0.5, point[2]],
        );
        close(
            app.state.entity_position(leaf).unwrap(),
            [top[0], top[1] + 0.5, top[2]],
        );
        let moved = app.state.world().world_data();
        assert!(app.state.undo().unwrap());
        assert_eq!(app.state.world().world_data(), before);
        assert!(app.state.redo().unwrap());
        assert_eq!(app.state.world().world_data(), moved);
        assert!(app.state.undo().unwrap() && app.state.undo().unwrap());
        assert_eq!(app.state.world().world_data(), baseline);
        // 正面机位让 Z 旋转环保持圆形，故可用已知角度验证跨越半圈的累计量和圆心。
        app.orbit = super::super::navigation::Orbit::from_world(EditorState::demo().world());
        app.state.select(Some(parent));
        frame(&mut app, tap(Key::F), None);
        press(w, &mut frame, &mut app, "Pivot", None);
        // Inspector 的材质来源也叫 Local，按视口顶部的位置命中工具栏。
        let (screen, rect) = frame(&mut app, vec![], None);
        let local = screen
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == "Local" && t.pos.y < rect.top() => {
                    Some(t.pos + t.galley.rect.center().to_vec2())
                }
                _ => None,
            })
            .unwrap();
        frame(&mut app, vec![PointerMoved(local)], None);
        for down in [true, false] {
            frame(&mut app, vec![pointer(local, down)], None);
        }
        let (out, _) = frame(&mut app, vec![], None);
        let [center, x] = x_axis(&out);
        let radius = x.distance(center);
        let pivot = app.state.entity_position(parent).unwrap();
        let anchor = branch_center(&mut app);
        assert!(anchor[1] > pivot[1] + 0.5);
        let at = |i: i32| {
            let (s, c) = ((45. + i as f32 * 30.).to_radians()).sin_cos();
            center + egui::vec2(c, -s) * radius
        };
        frame(&mut app, tap(Key::E), None);
        for cancel in [true, false] {
            frame(&mut app, vec![PointerMoved(at(0))], None);
            frame(&mut app, vec![pointer(at(0), true)], None);
            for step in 1..=7 {
                frame(&mut app, vec![PointerMoved(at(step))], None);
            }
            let (out, _) = frame(&mut app, vec![], Some(&shot("turn")));
            let msg = readout(&out);
            assert!(!app
                .status
                .as_deref()
                .is_some_and(|v| v.contains("canceled")));
            assert!(
                msg.contains("World Z") && msg.contains("+210.00°") && msg.contains("Snap 15°"),
                "{msg}"
            );
            if cancel {
                frame(&mut app, tap(Key::Escape), None);
                assert!(app.gizmo.is_none() && app.state.can_redo());
                assert_eq!(app.state.selected(), Some(parent));
            }
            frame(&mut app, vec![pointer(at(7), false)], None);
            if !cancel {
                let angle = 210_f32.to_radians();
                let d = pivot[1] - anchor[1];
                close(
                    app.state.entity_position(parent).unwrap(),
                    [
                        anchor[0] - d * angle.sin(),
                        anchor[1] + d * angle.cos(),
                        anchor[2],
                    ],
                );
                assert!(app.state.undo().unwrap());
            }
            assert_eq!(app.state.world().world_data(), baseline);
        }
        frame(&mut app, tap(Key::R), None);
        frame(&mut app, vec![], Some(&shot("scale")));
        for uniform in [true, false] {
            let start = if uniform { center } else { x };
            let end = start + egui::vec2(40., 0.);
            frame(&mut app, vec![PointerMoved(start)], None);
            frame(&mut app, vec![pointer(start, true)], None);
            frame(&mut app, vec![PointerMoved(end)], None);
            let (out, _) = frame(
                &mut app,
                vec![],
                Some(&shot(if uniform { "uniform" } else { "single" })),
            );
            let msg = readout(&out);
            assert!(msg.contains("1.50×"), "{msg}");
            frame(&mut app, vec![pointer(end, false)], None);
            let expected = if uniform { [1.5; 3] } else { [1.5, 1., 1.] };
            close(app.state.entity_scale(parent).unwrap(), expected);
            close(branch_center(&mut app), anchor);
            assert!(app.state.undo().unwrap());
            assert_eq!(app.state.world().world_data(), baseline);
        }
        println!("{w}: rotated parent local X +0.5 m, Z 210°, center {anchor:?}, scales 1.50");
    }
}
