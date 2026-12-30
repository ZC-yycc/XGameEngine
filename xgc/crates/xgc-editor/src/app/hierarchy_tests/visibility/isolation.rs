//! 隔离只是 Scene 的临时可见范围，不能抹掉本来隐藏的后代或污染游戏相机。
use super::super::{instances::menu, key};
use super::{click, egui, static_project, toggle, EditorState, EntityId, HierarchyUi};

fn shortcut(ui: &mut HierarchyUi<'_>) {
    let mut event = key(egui::Key::H);
    if let egui::Event::Key { modifiers, .. } = &mut event {
        *modifiers = egui::Modifiers::SHIFT;
    }
    ui.input(egui::RawInput {
        events: vec![event],
        modifiers: egui::Modifiers::SHIFT,
        ..Default::default()
    });
    ui.frame(vec![]);
}

#[test]
fn scene_isolation_tracks_branches_and_restores_visibility_and_picking() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    let id = EntityId::from_raw;
    let before = ui.app.state.world().world_data();
    toggle(&mut ui, "#15", false);
    toggle(&mut ui, "#14", true);
    ui.app.state.select_many(vec![id(13), id(14)]);
    shortcut(&mut ui);
    assert!(ui.app.tree.hidden().contains(&id(22)), "隔离未排除立柱");
    assert!(!ui.app.tree.hidden().contains(&id(13)));
    assert!(ui.app.tree.hidden().contains(&id(15)));
    assert!(!ui.app.tree.pickable(id(14)));
    ui.app.state.select(None);
    ui.frame(vec![]);
    assert!(!ui.app.tree.pickable(id(22)));
    click(&mut ui, "Exit Isolation");
    assert_eq!(ui.app.tree.hidden().len(), 1);
    assert!(ui.app.tree.hidden().contains(&id(15)));
    assert!(!ui.app.tree.pickable(id(14)) && ui.app.tree.pickable(id(22)));
    assert!(
        ui.app.state.world().world_data() == before
            && !ui.app.state.is_dirty()
            && !ui.app.state.can_undo()
    );
}

#[test]
fn scene_isolation_context_lock_uses_independent_roots_only() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1440);
    let id = EntityId::from_raw;
    toggle(&mut ui, "#14", true);
    let selected = vec![id(13), id(14), id(22)];
    ui.app.state.select_many(selected.clone());
    for (label, allowed) in [("Lock Picking", false), ("Unlock Picking", true)] {
        menu(&mut ui, "Platform");
        click(&mut ui, label);
        ui.frame(vec![]);
        assert_eq!(ui.app.state.selection(), selected);
        for n in [13, 22, 23, 24] {
            assert_eq!(ui.app.tree.pickable(id(n)), allowed);
        }
        assert!(!ui.app.tree.pickable(id(14)));
        assert!(ui.app.tree.hidden().is_empty());
    }
    assert!(!ui.app.state.is_dirty() && !ui.app.state.can_undo());
}

#[test]
#[ignore = "实际 GPU 视口和临时工程"]
fn scene_isolation_frame_button_applies_to_multiple_objects() {
    use super::super::{
        gpu::{frames_at, pointer},
        EditorApp,
    };
    let temp = static_project();
    let mut app = EditorApp::new(EditorState::open(&temp.0).unwrap(), Default::default());
    app.content_open = Some(false);
    app.state
        .select_many([13, 22].map(EntityId::from_raw).to_vec());
    let mut frame = frames_at(1280, 720, std::time::Instant::now);
    frame(&mut app, vec![], None);
    let (_, rect) = frame(&mut app, vec![], None);
    let pos = rect.right_top() - egui::vec2(50., 19.);
    let size = app.viewport.as_ref().unwrap().size;
    let before = app.orbit.view(size);
    frame(&mut app, vec![egui::Event::PointerMoved(pos)], None);
    for pressed in [true, false] {
        frame(&mut app, vec![pointer(pos, pressed)], None);
    }
    frame(&mut app, vec![], None);
    assert_ne!(app.orbit.view(size), before, "工具栏仍限制为单选");
    assert!(!app.state.is_dirty());
}

#[test]
#[ignore = "使用只读 XGC_SAVE_PROJECT 和 XGC_WINDOWS_OUTPUT，需要 GPU"]
fn scene_isolation_compare_game_and_scene_at_three_widths() {
    use super::super::{
        game::pixels,
        gpu::{frames_at, press},
        instances::secondary,
        text, EditorApp,
    };
    use std::path::PathBuf;
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    let read = |app: &EditorApp<'_>| {
        let vp = app.viewport.as_ref().unwrap();
        vp.context
            .read_texture_rgba8(&vp.texture, vp.size[0], vp.size[1])
            .unwrap()
    };
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let mut frame = frames_at(width, height, std::time::Instant::now);
        let mut app = EditorApp::new(EditorState::load(&root, false).unwrap(), Default::default());
        let before = app.state.world().world_data();
        let shot = |tag: &str| out.join(format!("{tag}-{width}.png"));
        app.content_open = Some(false);
        for label in ["Window", "Game"] {
            press(width, &mut frame, &mut app, label, None);
        }
        let selected = [13, 16].map(EntityId::from_raw).to_vec();
        app.state.select_many(selected.clone());
        frame(&mut app, vec![], None);
        let (output, _) = frame(&mut app, vec![], Some(&shot("base")));
        let original = read(&app);
        let game = pixels(&app);
        let pos = text(&output, "#13");
        frame(&mut app, vec![egui::Event::PointerMoved(pos)], None);
        for pressed in [true, false] {
            frame(&mut app, vec![secondary(pos, pressed)], None);
        }
        press(
            width,
            &mut frame,
            &mut app,
            "Isolate Selection",
            Some(&shot("menu")),
        );
        frame(&mut app, vec![], None);
        frame(&mut app, vec![], Some(&shot("isolated")));
        let delta = read(&app)
            .chunks_exact(4)
            .zip(original.chunks_exact(4))
            .filter(|(a, b)| a != b)
            .count();
        assert!(delta > 100);
        assert!(pixels(&app) == game);
        assert!(app.tree.hidden().contains(&EntityId::from_raw(22)));
        assert!(app.tree.pickable(EntityId::from_raw(14)));
        assert_eq!(app.state.selection(), selected);
        press(width, &mut frame, &mut app, "Exit Isolation", None);
        frame(&mut app, vec![], None);
        frame(&mut app, vec![], Some(&shot("exit")));
        assert!(read(&app) == original && pixels(&app) == game);
        assert!(
            app.state.world().world_data() == before
                && !app.state.is_dirty()
                && !app.state.can_undo()
        );
        eprintln!("{width} Scene changes {delta}, Game changes 0, restore changes 0");
    }
}
