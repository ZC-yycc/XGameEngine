//! 只从窗口菜单进入，检查可见性检查器与场景可以独立工作。
use super::{click, static_project, text, visible_text, EditorState, HierarchyUi};

#[test]
fn occlusion_window_clears_closed_play_snapshot_before_next_run() {
    let project = static_project();
    let state = EditorState::open(&project.0).unwrap();
    let mut ui = HierarchyUi::with_state(state, 1280);
    ui.app.state.play(Default::default()).unwrap();
    ui.app.state.pause();
    ui.app
        .occlusion
        .finish(&ui.app.state, Some(Default::default()));
    ui.frame(vec![]);
    assert!(ui.app.occlusion.sample.is_some());
    ui.app.state.stop();
    ui.frame(vec![]);
    assert!(ui.app.occlusion.sample.is_none());
}

#[test]
fn occlusion_window_opens_alongside_scene_and_survives_docking() {
    let project = static_project();
    let state = EditorState::open(&project.0).unwrap();
    let before = state.world().world_data();
    let mut ui = HierarchyUi::with_state(state, 1280);
    click(&mut ui, "#13");
    let selection = ui.app.state.selected();
    click(&mut ui, "Window");
    click(&mut ui, "Occlusion");
    let screen = ui.frame(vec![]);
    text(&screen, "Perspective");
    text(&screen, "Frustum culling");
    text(&screen, "Capture Frame");
    assert!(visible_text(&screen, "Bake").is_none());
    assert!(ui.app.prompt.is_none());
    click(&mut ui, "#14");
    assert_ne!(ui.app.state.selected(), selection);
    click(&mut ui, "Dock Right");
    ui.frame(vec![]);
    text(&ui.frame(vec![]), "Dock Bottom");
    click(&mut ui, "Maximize");
    ui.frame(vec![]);
    text(&ui.frame(vec![]), "Restore");
    click(&mut ui, "Restore");
    ui.frame(vec![]);
    click(&mut ui, "Close");
    assert!(visible_text(&ui.frame(vec![]), "Capture Frame").is_none());
    click(&mut ui, "Window");
    click(&mut ui, "Occlusion");
    text(&ui.frame(vec![]), "Capture Frame");
    assert!(before == ui.app.state.world().world_data());
    assert!(!ui.app.state.is_dirty() && !ui.app.state.can_undo());
}

#[test]
#[ignore = "需要 GPU、XGC_SAVE_PROJECT 和 XGC_WINDOWS_OUTPUT，原工程仅供读取"]
fn occlusion_window_two_views_at_three_widths() {
    use crate::app::{
        hierarchy_tests::gpu::{frames_at, pointer, press},
        EditorApp,
    };
    use std::path::PathBuf;
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let mut frame = frames_at(width, height, std::time::Instant::now);
        let mut app = EditorApp::new(EditorState::load(&root, false).unwrap(), Default::default());
        let original = app.state.world().world_data();
        let shot = |tag: &str| out.join(format!("{tag}-{width}.png"));
        for label in ["Window", "Game"] {
            press(width, &mut frame, &mut app, label, None);
        }
        let (screen, rect) = frame(&mut app, vec![], None);
        let pos = super::egui::pos2(rect.min.x - 51., text(&screen, "#16").y);
        frame(&mut app, vec![super::egui::Event::PointerMoved(pos)], None);
        for down in [true, false] {
            frame(&mut app, vec![pointer(pos, down)], None);
        }
        frame(&mut app, vec![], None);
        let spinner = xgc_base::EntityId::from_raw(16);
        assert!(app.tree.flags.hidden().contains(&spinner));
        for label in ["Window", "Occlusion", "Capture Frame"] {
            press(width, &mut frame, &mut app, label, None);
        }
        frame(&mut app, vec![], None);
        let (screen, _) = frame(&mut app, vec![], Some(&shot("scene")));
        text(&screen, "Direct submission");
        let capture = app.occlusion.sample.as_ref().unwrap();
        let scene = &capture.scene.as_ref().unwrap().view;
        let game = &capture.game.as_ref().unwrap().view;
        assert_eq!(app.occlusion.sequence, 1);
        assert_ne!(game.eye, scene.eye);
        assert_eq!(game.instances.len(), scene.instances.len() + 1);
        assert!(!scene.instances.iter().any(|i| i.entity == spinner));
        assert!(game.instances.iter().any(|i| i.entity == spinner));
        assert_eq!(scene.groups, 0);
        assert_eq!(scene.culled, 0);
        assert!(scene.instances.iter().all(|i| i.group.is_none()));
        eprintln!(
            "width {width} Scene {} Game {}",
            scene.instances.len(),
            game.instances.len()
        );
        for label in ["Game View", "Name or #ID"] {
            press(width, &mut frame, &mut app, label, None);
        }
        frame(&mut app, vec![super::egui::Event::Text("#16".into())], None);
        press(
            width,
            &mut frame,
            &mut app,
            "#16  Spinner",
            Some(&shot("find")),
        );
        assert_eq!(app.state.selected(), Some(spinner));
        press(width, &mut frame, &mut app, "Dock Right", None);
        frame(&mut app, vec![], None);
        let (screen, _) = frame(&mut app, vec![], None);
        let row = text(&screen, "#16  Spinner");
        assert!(
            row.y < height as f32 - 33.,
            "右栏的搜索结果被挤出屏幕 {row:?}"
        );
        press(width, &mut frame, &mut app, "Maximize", Some(&shot("side")));
        frame(&mut app, vec![], None);
        press(width, &mut frame, &mut app, "Restore", Some(&shot("max")));
        frame(&mut app, vec![], None);
        assert_eq!(app.occlusion.sequence, 1);
        press(width, &mut frame, &mut app, "Clear", None);
        assert!(app.occlusion.sample.is_none());
        assert!(original == app.state.world().world_data() && !app.state.can_undo());
    }
}

#[test]
#[ignore = "需要 GPU 和 XGC_WINDOWS_OUTPUT，构造满足成组剔除门槛的真实静态绘制列表"]
fn occlusion_window_large_batch_exact_ids_at_three_widths() {
    use crate::app::{
        hierarchy_tests::gpu::{frames_at, press},
        EditorApp,
    };
    use std::path::PathBuf;
    use xgc_world::{GlobalTransform, MeshRenderer, Name, Transform, World};
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let mut frame = frames_at(width, height, std::time::Instant::now);
        let mut world = World::new();
        for i in 0..2048 {
            let x = if i < 1024 { 0. } else { 600. };
            let t = Transform {
                position: [
                    x + (i % 32) as f32 * 0.10,
                    0.,
                    (i % 1024 / 32) as f32 * 0.10,
                ],
                scale: [0.08; 3],
                ..Default::default()
            };
            world.spawn((
                Name {
                    value: format!("Tile {i}"),
                },
                t,
                GlobalTransform::from_local(&t),
                MeshRenderer {
                    model: "builtin://cube".into(),
                },
            ));
        }
        let mut app = EditorApp::new(EditorState::new(world), Default::default());
        let original = app.state.world().world_data();
        let shot = |tag: &str| out.join(format!("{tag}-{width}.png"));
        for label in ["Window", "Occlusion", "Capture Frame"] {
            press(width, &mut frame, &mut app, label, None);
        }
        frame(&mut app, vec![], None);
        let (screen, _) = frame(&mut app, vec![], Some(&shot("batch")));
        text(&screen, "Grouped instances");
        let capture = app.occlusion.sample.as_ref().unwrap();
        assert!(capture.game.is_none());
        let view = &capture.scene.as_ref().unwrap().view;
        assert_eq!(view.instances.len(), 2048);
        assert_eq!(
            view.instances.iter().filter(|item| item.culled).count(),
            view.culled
        );
        assert_eq!(view.culled, 1024);
        eprintln!(
            "width {width} groups {} culled {} calls {}",
            view.groups, view.culled, view.draw_calls
        );
        let id = view.instances.iter().find(|i| i.culled).unwrap().entity;
        let key = app.state.world().key(id).unwrap();
        let name = app.state.world().get::<Name>(key).unwrap().value.clone();
        press(width, &mut frame, &mut app, "Culled only", None);
        press(
            width,
            &mut frame,
            &mut app,
            &format!("#{id}  {name}"),
            Some(&shot("culled")),
        );
        assert_eq!(app.state.selected(), Some(id));
        assert!(original == app.state.world().world_data() && !app.state.can_undo());
        if width == 1280 {
            let new_id = app.state.spawn_entity("Probe").unwrap();
            app.state.select(Some(new_id));
            let (screen, _) = frame(&mut app, vec![], Some(&shot("stale")));
            text(&screen, "World changed. Capture again to select objects.");
            press(width, &mut frame, &mut app, &format!("#{id}  {name}"), None);
            assert_eq!(app.state.selected(), Some(new_id));
            app.state.undo().unwrap();
            app.state.select(None);
            let (screen, _) = frame(&mut app, vec![], None);
            text(&screen, "World changed. Capture again to select objects.");
            press(width, &mut frame, &mut app, "Capture Frame", None);
            press(width, &mut frame, &mut app, &format!("#{id}  {name}"), None);
            assert_eq!(app.occlusion.sequence, 2);
            assert_eq!(app.state.selected(), Some(id));
        }
    }
}
