//! 先复制一个与下一次多选无关的叶子，确保 Ctrl+C 不会留下一份过期内容。
use super::{egui, key, shortcut, EditorState, EntityId, HierarchyUi, Parent};
use crate::app::first_frame_tests::static_project;

#[test]
fn selection_clipboard_replaces_stale_leaf_and_pastes_each_root_once() {
    let temp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&temp.0).unwrap(), 1280);
    let before = ui.app.state.world().world_data();
    let id = EntityId::from_raw;
    ui.app.state.select(Some(id(24)));
    ui.frame(vec![]);
    shortcut(&mut ui, key(egui::Key::C));
    ui.app.state.select_many(vec![id(13), id(14), id(22)]);
    shortcut(&mut ui, egui::Event::Copy);
    shortcut(&mut ui, key(egui::Key::V));
    let state = &mut ui.app.state;
    assert_eq!(
        state.world().len(),
        before.entities.len() + 6,
        "粘贴了旧叶子或重复复制子树"
    );
    let roots = state.selection();
    assert_eq!(roots.len(), 2);
    for root in &roots {
        let world = state.world();
        assert!(!world.has::<Parent>(world.key(*root).unwrap()));
        let mut rows = Vec::new();
        crate::hierarchy::rebuild(&mut rows, world);
        let members = crate::hierarchy::branch(&rows, *root);
        assert_eq!(members.len(), 3);
        assert!(members
            .iter()
            .all(|item| before.entities.iter().all(|e| e.id != *item)));
    }
    assert!(state.undo().unwrap());
    assert!(state.world().world_data() == before && !state.can_undo());
}

#[test]
fn selection_clipboard_duplicate_preserves_an_external_parent() {
    let temp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&temp.0).unwrap(), 1280);
    let before = ui.app.state.world().world_data();
    let id = EntityId::from_raw;
    ui.app.state.select_many(vec![id(14), id(23)]);
    ui.frame(vec![]);
    shortcut(&mut ui, key(egui::Key::D));
    let state = &mut ui.app.state;
    assert_eq!(state.world().len(), before.entities.len() + 4);
    let mut parents = Vec::new();
    for root in state.selection() {
        assert!(![id(14), id(23)].contains(&root));
        let world = state.world();
        parents.push(
            world
                .get::<Parent>(world.key(root).unwrap())
                .unwrap()
                .entity,
        );
    }
    parents.sort_unstable();
    assert_eq!(parents, vec![id(13), id(22)]);
    assert!(state.undo().unwrap());
    assert!(state.world().world_data() == before);
}

#[test]
#[ignore = "需要 GPU，使用临时工程和 XGC_WINDOWS_OUTPUT"]
fn selection_clipboard_duplicate_and_frame_at_three_widths() {
    use crate::app::{
        hierarchy_tests::gpu::{frames_at, press},
        EditorApp,
    };
    use std::{path::PathBuf, time::Instant};
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let scratch = static_project();
        let mut app = EditorApp::new(EditorState::open(&scratch.0).unwrap(), Default::default());
        app.content_open = Some(false);
        let before = app.state.world().world_data();
        let mut frame = frames_at(width, height, Instant::now);
        let selected = [13, 14, 22].map(EntityId::from_raw);
        app.state.select_many(selected.to_vec());
        frame(&mut app, vec![], None);
        let mut duplicate = key(egui::Key::D);
        if let egui::Event::Key { modifiers, .. } = &mut duplicate {
            *modifiers = egui::Modifiers::CTRL | egui::Modifiers::COMMAND;
        }
        frame(&mut app, vec![duplicate], None);
        let roots = app.state.selection();
        assert_eq!(roots.len(), 2);
        assert_eq!(app.state.world().len(), before.entities.len() + 6);
        assert!(roots.iter().all(|r| !selected.contains(r)));
        frame(
            &mut app,
            vec![],
            Some(&out.join(format!("duplicate-{width}.png"))),
        );
        press(width, &mut frame, &mut app, "Transform Selection", None);
        press(width, &mut frame, &mut app, "Scale Group", None);
        frame(&mut app, vec![key(egui::Key::F)], None);
        frame(
            &mut app,
            vec![],
            Some(&out.join(format!("focus-{width}.png"))),
        );
        assert_eq!(app.state.selection(), roots);
        assert!(app.state.undo().unwrap());
        assert!(app.state.undo().unwrap());
        assert!(app.state.world().world_data() == before && !app.state.can_undo());
        frame(&mut app, vec![], None);
        frame(
            &mut app,
            vec![],
            Some(&out.join(format!("undo-{width}.png"))),
        );
    }
}
