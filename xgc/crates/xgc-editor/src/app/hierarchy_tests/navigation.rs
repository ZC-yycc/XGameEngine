//! 观察机位与场景历史、试玩和工作布局分别验证。
use super::{egui, gpu::pointer, key, text, EditorState, HierarchyUi};

fn tap(key_code: egui::Key) -> Vec<egui::Event> {
    let mut up = key(key_code);
    if let egui::Event::Key { pressed, .. } = &mut up {
        *pressed = false;
    }
    vec![key(key_code), up]
}

fn click(ui: &mut HierarchyUi<'_>, label: &str) {
    let p = text(&ui.frame(vec![]), label);
    ui.frame(vec![egui::Event::PointerMoved(p)]);
    for down in [true, false] {
        ui.frame(vec![pointer(p, down)]);
    }
}

#[test]
fn scene_navigation_returns_to_the_actual_view_before_focus_and_home() {
    let mut ui = HierarchyUi::with_state(EditorState::demo(), 1280);
    let app = &mut ui.app;
    let size = [684, 580];
    let mut renderer = xgc_render::Renderer::new(app.viewport_meshes());
    let mut views = vec![app.orbit.view(size)];
    let before = app.state.world().world_data();
    for id in app.state.entities().into_iter().rev().map(|e| e.id) {
        app.state.select(Some(id));
        app.focus_selection();
        app.orbit
            .apply_focus(&app.state, &mut renderer, size, || {
                app.tree.rows_for(&app.state)
            })
            .unwrap();
        assert_ne!(views.last().unwrap(), &app.orbit.view(size));
        views.push(app.orbit.view(size));
    }
    ui.frame(tap(egui::Key::Home));
    assert_eq!(ui.app.orbit.view(size), views[0]);
    for expected in views.iter().rev() {
        click(&mut ui, "Back");
        assert_eq!(&ui.app.orbit.view(size), expected);
    }
    assert_eq!(ui.app.state.world().world_data(), before);
    assert!(!ui.app.state.is_dirty());
}

#[test]
fn scene_navigation_restore_button_shows_f11_and_preserves_queries() {
    for w in [960, 1280, 1440, 1920] {
        let mut ui = HierarchyUi::with_state(EditorState::demo(), w);
        ui.app.field_query = "position".into();
        ui.frame(tap(egui::Key::R));
        ui.frame(tap(egui::Key::F11));
        assert!(ui.app.immersive);
        click(&mut ui, "Restore   F11");
        assert!(!ui.app.immersive);
        assert_eq!(ui.app.gizmo_mode, super::super::GizmoMode::Scale);
        assert_eq!(ui.app.field_query, "position");
    }
}

#[test]
fn scene_navigation_projection_switches_in_render_and_picking() {
    let mut ui = HierarchyUi::with_state(EditorState::demo(), 1280);
    let size = [684, 580];
    let initial = ui.app.orbit.view(size);
    click(&mut ui, "Perspective");
    let (matrix, _) = ui.app.orbit.view(size);
    assert_ne!(matrix, initial.0);
    let ray = |x| xgc_render::view_segment(matrix, [x, 0.]).unwrap();
    let [a, b] = ray(0.4);
    assert!((a[0] - b[0]).abs() < 1e-4);
    click(&mut ui, "Orthographic");
    assert_eq!(initial, ui.app.orbit.view(size));
}

fn alt(code: egui::Key) -> Vec<egui::Event> {
    let mut events = tap(code);
    for event in &mut events {
        if let egui::Event::Key { modifiers, .. } = event {
            *modifiers = egui::Modifiers::ALT;
        }
    }
    events
}

#[test]
#[ignore = "读取 XGC_FOCUS_PROJECT 并将三档 GPU 截图写到 XGC_WINDOWS_OUTPUT"]
fn scene_navigation_ortho_grid_focus_and_restore_at_three_widths() {
    use super::{
        game::pixels,
        gpu::{frames_at, press},
        EditorApp, EntityId,
    };
    use std::path::PathBuf;
    let root = PathBuf::from(std::env::var_os("XGC_FOCUS_PROJECT").unwrap());
    let dir = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let snap = |tag: &str| dir.join(format!("{tag}-{w}.png"));
        let mut frame = frames_at(w, h, std::time::Instant::now);
        let mut app = EditorApp::new(EditorState::load(&root, false).unwrap(), Default::default());
        let baseline = app.state.world().world_data();
        let size = [800, 500];
        let initial = app.orbit.view(size);
        let mut views = vec![initial];
        for id in [24, 22, 25] {
            app.state.select(Some(EntityId::from_raw(id)));
            frame(&mut app, tap(egui::Key::F), None);
            let view = app.orbit.view(size);
            assert_ne!(Some(&view), views.last());
            views.push(view);
        }
        let (out, normal) = frame(&mut app, vec![], Some(&snap("fox")));
        text(&out, "Back");
        app.field_query = "position".into();
        frame(&mut app, tap(egui::Key::F11), None);
        assert!(app.immersive);
        press(w, &mut frame, &mut app, "Restore   F11", Some(&snap("max")));
        assert!(!app.immersive);
        let (_, restored) = frame(&mut app, vec![], None);
        assert_eq!(normal, restored);
        assert_eq!(app.field_query, "position");
        for view in views[..3].iter().rev() {
            frame(&mut app, alt(egui::Key::ArrowLeft), None);
            assert_eq!(&app.orbit.view(size), view);
        }
        frame(&mut app, alt(egui::Key::ArrowRight), None);
        assert_eq!(app.orbit.view(size), views[1]);
        frame(&mut app, tap(egui::Key::Home), None);
        assert_eq!(initial, app.orbit.view(size));
        for label in ["Window", "Game"] {
            press(w, &mut frame, &mut app, label, None);
        }
        let (screen, canvas) = frame(&mut app, vec![], Some(&snap("both")));
        let original = pixels(&app);
        let y = text(&screen, "Y");
        assert!(canvas.contains(y));
        let selected = app.state.selected();
        frame(&mut app, vec![egui::Event::PointerMoved(y)], None);
        for down in [true, false] {
            frame(&mut app, vec![pointer(y, down)], None);
        }
        let (screen, rect) = frame(&mut app, vec![], Some(&snap("top")));
        assert_eq!(app.state.selected(), selected);
        text(&screen, "Orthographic");
        let view = app.orbit.view(app.viewport.as_ref().unwrap().size);
        let [from, to] = xgc_render::view_segment(view.0, [0.3, 0.3]).unwrap();
        assert!(
            from[1] > to[1] && (from[0] - to[0]).abs() < 1e-4 && (from[2] - to[2]).abs() < 1e-4
        );
        let spinner = EntityId::from_raw(16);
        let p = rect.min
            + egui::Vec2::from(
                crate::gizmo::project(
                    view.0,
                    app.state.entity_position(spinner).unwrap(),
                    rect.size().into(),
                )
                .unwrap(),
            );
        assert!(rect.contains(p));
        frame(&mut app, vec![egui::Event::PointerMoved(p)], None);
        for down in [true, false] {
            frame(&mut app, vec![pointer(p, down)], None);
        }
        // 俯视时 #20 的正下方正是 #16。先命中上方箱子，隐藏箱子后再点同一个像素。
        let high = EntityId::from_raw(20);
        assert_eq!(app.state.selected(), Some(high));
        let (out, _) = frame(&mut app, vec![], Some(&snap("crate")));
        let eye = egui::pos2(rect.min.x - 51., text(&out, "#20").y);
        for pos in [eye, p] {
            frame(&mut app, vec![egui::Event::PointerMoved(pos)], None);
            for down in [true, false] {
                frame(&mut app, vec![pointer(pos, down)], None);
            }
            frame(&mut app, vec![], None);
        }
        assert!(app.tree.flags.hidden().contains(&high));
        assert_eq!(app.state.selected(), Some(spinner));
        press(w, &mut frame, &mut app, "View", None);
        press(w, &mut frame, &mut app, "Show Grid", Some(&snap("menu")));
        let (out, _) = frame(&mut app, vec![], Some(&snap("grid")));
        let grid_lines = out
            .shapes
            .iter()
            .filter(|shape| match &shape.shape {
                egui::Shape::LineSegment { points, .. } => {
                    points[0].distance(points[1]) > rect.height() * 0.8
                        && rect.expand(1.).contains(points[0])
                }
                _ => false,
            })
            .count();
        assert!(grid_lines > 5, "缺少可见网格 {grid_lines}");
        let game = pixels(&app);
        assert_eq!(original.len(), game.len());
        let changed = original.iter().zip(&game).filter(|(a, b)| a != b).count();
        assert_eq!(changed, 0);
        press(w, &mut frame, &mut app, "Orthographic", None);
        let (out, _) = frame(&mut app, vec![], Some(&snap("perspective")));
        text(&out, "Perspective");
        assert_eq!(app.state.world().world_data(), baseline);
        assert!(!app.state.is_dirty() && !app.state.can_undo());
        println!("{w} 3 views restored, top hit {spinner} at {p:?}, {grid_lines} grid lines, Game changed bytes {changed}");
    }
}

#[test]
fn scene_navigation_compass_captures_a_click_followed_by_pointer_gone() {
    let mut app = super::EditorApp::new(EditorState::demo(), Default::default());
    let ctx = egui::Context::default();
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800., 450.));
    let p = rect.left_bottom() + egui::vec2(54., -89.);
    let mut frame = |events| {
        let mut caught = false;
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(rect),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::none())
                    .show(ctx, |ui| {
                        let response = ui.allocate_rect(rect, egui::Sense::click_and_drag());
                        caught = app.orbit.compass_input(&response);
                    });
            },
        );
        caught
    };
    frame(vec![]);
    assert!(frame(vec![
        egui::Event::PointerMoved(p),
        pointer(p, true),
        pointer(p, false),
        egui::Event::PointerGone
    ]));
    assert_eq!(app.orbit.projection(), "Orthographic");
}
