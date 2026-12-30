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
            .apply_focus(&app.state, &mut app.tree, &mut renderer, size)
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
        let p = crate::gizmo::project(
            view.0,
            app.state.entity_position(spinner).unwrap(),
            rect.size().into(),
        )
        .unwrap()
            + rect.min.to_vec2();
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
        assert!(app.tree.hidden().contains(&high));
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
    let center = rect.center();
    frame(vec![
        egui::Event::PointerMoved(center),
        pointer(center, true),
    ]);
    assert!(
        !frame(vec![pointer(center, false), egui::Event::PointerMoved(p)]),
        "松手后移到方位盘不应拦截 Scene 的点选"
    );
    assert!(frame(vec![
        egui::Event::PointerMoved(p),
        pointer(p, true),
        pointer(p, false),
        egui::Event::PointerGone
    ]));
    assert_eq!(app.orbit.projection(), "Orthographic");
}

#[test]
fn scene_tabs_return_keeps_camera_filters_lock_and_original_search_selection() {
    let tmp = crate::app::first_frame_tests::static_project();
    let file = tmp.0.join("showcase.json");
    let bytes = std::fs::read(&file).unwrap();
    std::fs::write(tmp.0.join("empty.json"), &bytes).unwrap();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    let size = [684, 580];
    let start = ui.app.orbit.view(size);
    for label in ["#13", "Lock", "Search properties"] {
        click(&mut ui, label);
    }
    ui.frame(vec![egui::Event::Paste("core.name".into())]);
    click(&mut ui, "Search objects");
    ui.frame(vec![egui::Event::Paste("Pillar".into())]);
    ui.frame(tap(egui::Key::ArrowDown));
    click(&mut ui, "Perspective");
    let camera = ui.app.orbit.view(size);
    assert_ne!(start, camera);
    let target = Some(super::EntityId::from_raw(22));
    let origin = Some(super::EntityId::from_raw(13));
    assert_eq!(ui.app.state.selected(), target);
    click(&mut ui, "empty");
    assert!(ui.app.state.selected().is_none() && ui.app.state.inspector_pin().is_none());
    assert!(ui.app.object_query.is_empty() && ui.app.field_query.is_empty());
    assert_eq!(ui.app.orbit.view(size), start);
    click(&mut ui, "#14");
    click(&mut ui, "showcase");
    assert_eq!(ui.app.state.selected(), target);
    assert_eq!(ui.app.state.inspector_pin(), origin);
    assert_eq!(ui.app.orbit.view(size), camera);
    assert_eq!(ui.app.object_query, "Pillar");
    assert_eq!(ui.app.field_query, "core.name");
    let out = ui.frame(vec![]);
    text(&out, "Entity 13");
    text(&out, "Orthographic");
    ui.app.cancel_object_search();
    assert_eq!(ui.app.state.selected(), origin);
    click(&mut ui, "empty");
    assert_eq!(ui.app.state.selected(), Some(super::EntityId::from_raw(14)));
    assert!(!ui.app.state.is_dirty() && !ui.app.state.can_undo());
    assert_eq!(std::fs::read(file).unwrap(), bytes);
}

#[test]
fn scene_tabs_successful_save_remembers_selection_but_new_disk_version_cannot_retarget_it() {
    let tmp = crate::app::first_frame_tests::static_project();
    let file = tmp.0.join("showcase.json");
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    let ids = vec![super::EntityId::from_raw(14), super::EntityId::from_raw(22)];
    ui.app.state.checkpoint();
    ui.app
        .state
        .set_entity_position(ids[1], [-7., 0.5, 0.])
        .unwrap();
    ui.app.state.select_many(ids.clone());
    for label in ["Perspective", "empty", "Save and Open", "showcase"] {
        super::unsaved::click(&mut ui, label);
    }
    assert_eq!(ui.app.state.selection(), ids);
    assert!(!ui.app.state.is_dirty() && !ui.app.state.can_undo());
    text(&ui.frame(vec![]), "Orthographic");
    click(&mut ui, "empty");
    let mut disk = EditorState::open(&tmp.0).unwrap();
    disk.checkpoint();
    disk.set_entity_position(ids[1], [17., 0.5, 0.]).unwrap();
    disk.save().unwrap();
    let bytes = std::fs::read(&file).unwrap();
    click(&mut ui, "showcase");
    assert!(ui.app.state.selection().is_empty());
    text(&ui.frame(vec![]), "Perspective");
    assert_eq!(ui.app.state.world().world_data(), disk.world().world_data());
    assert_eq!(std::fs::read(file).unwrap(), bytes);
}

#[test]
fn scene_tabs_cancel_and_discard_do_not_keep_a_stale_target() {
    let tmp = crate::app::first_frame_tests::static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    let file = tmp.0.join("showcase.json");
    let bytes = std::fs::read(&file).unwrap();
    let id = super::EntityId::from_raw(14);
    ui.app.state.select(Some(id));
    ui.app.state.checkpoint();
    ui.app.state.set_entity_position(id, [4., 0., 0.]).unwrap();
    let before = ui.app.state.world().world_data();
    for label in ["Perspective", "empty", "Cancel"] {
        super::unsaved::click(&mut ui, label);
    }
    assert_eq!(ui.app.state.selected(), Some(id));
    assert_eq!(ui.app.state.world().world_data(), before);
    text(&ui.frame(vec![]), "Orthographic");
    for label in ["empty", "Discard and Open", "showcase"] {
        super::unsaved::click(&mut ui, label);
    }
    assert!(ui.app.state.selected().is_none());
    assert!(!ui.app.state.is_dirty() && !ui.app.state.can_undo());
    assert_eq!(std::fs::read(&file).unwrap(), bytes);
}

#[test]
#[ignore = "需要 GPU 和 XGC_SAVE_PROJECT 同级的 Dawnline，只读切换两个关卡"]
fn scene_tabs_three_sizes_real_project_keeps_pose_and_search_after_return() {
    use super::{
        gpu::{frames_at, press},
        shading::scene,
        EditorApp, EntityId,
    };
    use std::path::PathBuf;
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let project = root.parent().unwrap().join("Dawnline");
    let dir = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let shot = |tag: &str| dir.join(format!("{tag}-{w}.png"));
        let now = std::time::Instant::now();
        let mut frame = frames_at(w, h, || now);
        let mut app = EditorApp::new(
            EditorState::load(&project, false).unwrap(),
            Default::default(),
        );
        let before = app.state.world().world_data();
        app.content_open = Some(false);
        for label in ["#3", "Perspective", "Search properties"] {
            press(w, &mut frame, &mut app, label, None);
        }
        frame(
            &mut app,
            vec![egui::Event::Paste("core.transform".into())],
            None,
        );
        press(w, &mut frame, &mut app, "Search objects", None);
        frame(&mut app, vec![egui::Event::Paste("Hood".into())], None);
        frame(&mut app, vec![], None);
        let pose = app.orbit.view([800, 500]);
        let (_, rect) = frame(&mut app, vec![], Some(&shot("ridge")));
        let pixels = scene(&app);
        press(w, &mut frame, &mut app, "Summit", None);
        frame(&mut app, vec![], None);
        let (screen, _) = frame(&mut app, vec![], Some(&shot("summit")));
        text(&screen, "Perspective");
        assert!(scene(&app) != pixels);
        assert_eq!(app.state.current_scene(), Some("scenes/Summit.json"));
        assert!(
            app.object_query.is_empty()
                && app.field_query.is_empty()
                && app.state.selection().is_empty()
        );
        press(w, &mut frame, &mut app, "Ridge", None);
        frame(&mut app, vec![], None);
        let (screen, back) = frame(&mut app, vec![], Some(&shot("returned")));
        text(&screen, "Orthographic");
        text(&screen, "Entity 3");
        assert_eq!(app.state.selected(), Some(EntityId::from_raw(3)));
        assert_eq!(app.field_query, "core.transform");
        assert_eq!(app.object_query, "Hood");
        assert_eq!(app.orbit.view([800, 500]), pose);
        assert_eq!(back, rect);
        assert!(app.state.world().world_data() == before && !app.state.is_dirty());
        assert!(pixels == scene(&app), "切回 Ridge 后编辑机位的渲染像素变了");
    }
}

#[test]
fn scene_tabs_search_without_an_initial_selection_returns_to_none() {
    let tmp = crate::app::first_frame_tests::static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    let id = super::EntityId::from_raw(22);
    super::visibility::toggle(&mut ui, "#13", false);
    click(&mut ui, "Search objects");
    ui.frame(vec![egui::Event::Paste("Pillar".into())]);
    ui.frame(tap(egui::Key::ArrowDown));
    assert_eq!(ui.app.state.selected(), Some(id));
    click(&mut ui, "empty");
    assert!(ui.app.tree.hidden().is_empty());
    click(&mut ui, "showcase");
    ui.frame(vec![]);
    assert!(ui
        .app
        .tree
        .hidden()
        .contains(&super::EntityId::from_raw(13)));
    assert_eq!(ui.app.state.selected(), Some(id));
    ui.app.cancel_object_search();
    assert!(ui.app.state.selected().is_none());
    assert!(!ui.app.state.is_dirty());
}
