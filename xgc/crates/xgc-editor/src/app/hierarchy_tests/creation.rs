//! 从层级空白处开始操作，取消、失效和撤销都要核对真实工程。
use super::{
    apply::pillar,
    egui,
    instances::{menu, secondary},
    key, text,
    unsaved::click,
    EditorState, EntityId, HierarchyUi,
};
use crate::fixtures::model_project;
use std::fs;
use xgc_world::{GlobalTransform, MeshRenderer, Name, Parent, PrefabInstance};

fn blank(ui: &mut HierarchyUi<'_>) -> egui::FullOutput {
    let pos = egui::pos2(116., 399.);
    ui.frame(vec![]);
    ui.frame(vec![egui::Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        ui.frame(vec![secondary(pos, pressed)]);
    }
    ui.frame(vec![])
}

#[test]
fn cancel_and_create_from_empty_search() {
    let tmp = model_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    ui.app.object_query = "missing".into();
    let before = ui.app.state.world().world_data();
    let manifest = tmp.0.join("project.xgc");
    let disk = fs::read(&manifest).unwrap();
    text(&blank(&mut ui), "New Empty Object");
    click(&mut ui, "New Empty Object");
    ui.frame(vec![key(egui::Key::Escape)]);
    assert_eq!(ui.app.state.world().world_data(), before);
    assert_eq!(fs::read(&manifest).unwrap(), disk);
    assert!(!ui.app.state.can_undo());
    assert_eq!(ui.app.object_query, "missing");
    click(&mut ui, "New");
    click(&mut ui, "New Empty Object");
    ui.frame(vec![]);
    ui.frame(vec![egui::Event::Text("  桥头  ".into())]);
    ui.frame(vec![key(egui::Key::Enter)]);
    let id = ui.app.state.selected().unwrap();
    let world = ui.app.state.world();
    assert_eq!(
        world.get::<Name>(world.key(id).unwrap()).unwrap().value,
        "桥头"
    );
    assert!(ui.app.object_query.is_empty());
    assert_ne!(fs::read(&manifest).unwrap(), disk);
    assert!(ui.app.state.undo().unwrap() && !ui.app.state.can_undo());
    assert!(ui.app.state.world().key(id).is_none());
    assert!(ui.app.state.redo().unwrap());
    assert!(ui.app.state.world().key(id).is_some());
}

#[test]
fn paste_hidden_descendants_in_one_edit_and_keep_asset_ids() {
    let (_tmp, mut ui) = pillar();
    let source = EntityId::from_raw(22);
    ui.app.state.select(Some(EntityId::from_raw(13)));
    ui.app.object_query = "#22".into();
    menu(&mut ui, "#22");
    click(&mut ui, "Copy Object");
    assert!(!ui.app.state.can_undo());
    text(&blank(&mut ui), "Paste Object");
    click(&mut ui, "Paste Object");
    let root = ui.app.state.selected().unwrap();
    assert_ne!(source, root);
    let ids = ui.app.tree.branch(&ui.app.state, root);
    assert_eq!(ids.len(), 3);
    let w = ui.app.state.world();
    for (&id, original) in ids.iter().zip([22, 23, 24]) {
        let k = w.key(id).unwrap();
        assert_eq!(w.prefab_root(id).unwrap(), root);
        assert_eq!(
            w.get::<PrefabInstance>(k),
            w.get::<PrefabInstance>(w.key(EntityId::from_raw(original)).unwrap())
        );
        if id != root {
            assert!(ids.contains(&w.get::<Parent>(k).unwrap().entity));
        }
    }
    assert!(ui.app.state.undo().unwrap() && !ui.app.state.can_undo());
    assert!(ids.iter().all(|&id| ui.app.state.world().key(id).is_none()));
    assert!(ui.app.state.redo().unwrap());
    assert_eq!(ui.app.tree.branch(&ui.app.state, root), ids);
}

#[test]
fn add_model_rechecks_file_before_claiming_id_and_saves_guid() {
    let tmp = model_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    let path = tmp.0.join("Resources/Box.glb");
    let bytes = fs::read(&path).unwrap();
    let manifest = tmp.0.join("project.xgc");
    let disk = fs::read(&manifest).unwrap();
    text(&blank(&mut ui), "Add Model");
    click(&mut ui, "Add Model");
    click(&mut ui, "Box.glb");
    fs::write(&path, b"broken").unwrap();
    click(&mut ui, "Create Object");
    assert_eq!(fs::read(&manifest).unwrap(), disk);
    assert!(!ui.app.state.can_undo() && !ui.app.state.is_dirty());
    fs::write(&path, bytes).unwrap();
    click(&mut ui, "Refresh");
    click(&mut ui, "Create Object");
    let id = ui.app.state.selected().unwrap();
    assert!(ui.app.state.undo().unwrap() && !ui.app.state.can_undo());
    assert!(ui.app.state.world().key(id).is_none());
    assert!(ui.app.state.redo().unwrap());
    ui.app.state.save().unwrap();
    let saved = EditorState::open(&tmp.0).unwrap();
    let w = saved.world();
    let k = w.key(id).unwrap();
    assert_eq!(w.get::<Name>(k).unwrap().value, "Box");
    assert!(w.get::<GlobalTransform>(k).is_some());
    assert_eq!(
        w.get::<MeshRenderer>(k).unwrap().model,
        "guid://43b41a2008432f77ca7fbca93854f890"
    );
}

fn shortcut(ui: &mut HierarchyUi<'_>, event: egui::Event) {
    ui.input(egui::RawInput {
        modifiers: egui::Modifiers::CTRL | egui::Modifiers::COMMAND,
        events: vec![event],
        ..Default::default()
    });
}

#[test]
fn child_snapshot_keeps_world_pose_and_shortcuts_respect_text_input() {
    let (_tmp, mut ui) = pillar();
    let id = EntityId::from_raw(24);
    ui.app.state.select(Some(id));
    let w = ui.app.state.world();
    let original = *w.get::<GlobalTransform>(w.key(id).unwrap()).unwrap();
    shortcut(&mut ui, egui::Event::Copy);
    click(&mut ui, "Search objects");
    shortcut(&mut ui, egui::Event::Paste("#24".into()));
    assert_eq!(ui.app.object_query, "#24");
    assert!(!ui.app.state.can_undo());
    ui.frame(vec![key(egui::Key::Escape)]);
    ui.frame(vec![]);
    shortcut(&mut ui, key(egui::Key::V));
    let copy = ui.app.state.selected().unwrap();
    assert_ne!(copy, id);
    let w = ui.app.state.world();
    let k = w.key(copy).unwrap();
    assert!(!w.has::<Parent>(k) && !w.has::<PrefabInstance>(k));
    assert_eq!(*w.get::<GlobalTransform>(k).unwrap(), original);
    assert_eq!(
        w.get::<xgc_world::Transform>(k).unwrap().position,
        original.position
    );
    assert!(ui.app.state.undo().unwrap());
    click(&mut ui, "empty");
    shortcut(&mut ui, key(egui::Key::V));
    assert_eq!(ui.app.state.current_scene(), Some("empty.json"));
    assert!(!ui.app.state.can_undo() && !ui.app.state.is_dirty());
}

#[test]
fn play_blocks_clipboard_and_new_object() {
    let mut ui = HierarchyUi::with_state(EditorState::demo(), 1280);
    ui.app.state.select(Some(ui.app.state.entities()[0].id));
    ui.frame(vec![]);
    shortcut(&mut ui, key(egui::Key::C));
    click(&mut ui, "Play");
    assert!(ui.app.state.is_playing());
    let count = ui.app.state.world().len();
    shortcut(&mut ui, key(egui::Key::V));
    click(&mut ui, "New");
    let view = blank(&mut ui);
    assert!(super::visible_text(&view, "New Empty Object").is_none());
    assert!(ui.app.prompt.is_none());
    assert_eq!(ui.app.state.world().len(), count);
    assert!(!ui.app.state.can_undo());
}

#[test]
fn drop_previews_until_confirmation_and_keeps_the_typed_name() {
    let tmp = model_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    ui.app.content_open = Some(true);
    ui.frame(vec![]);
    let src = text(&ui.frame(vec![]), "Box.glb");
    let dst = egui::pos2(98., 331.);
    ui.button(src, true);
    for pos in [src - egui::vec2(0., 18.), dst, dst] {
        ui.frame(vec![egui::Event::PointerMoved(pos)]);
    }
    ui.button(dst, false);
    let view = ui.frame(vec![]);
    text(&view, "Resources/Box.glb");
    assert!(!ui.app.state.can_undo());
    let field = text(&view, "Object name");
    let confirm = text(&view, "Create Object");
    click(&mut ui, "Box");
    ui.frame(vec![egui::Event::Text("桥墩".into())]);
    click(&mut ui, "Built-in plane");
    assert_eq!(text(&ui.frame(vec![]), "Create Object"), confirm);
    assert_eq!(text(&ui.frame(vec![]), "Object name"), field);
    click(&mut ui, "桥墩");
    ui.frame(vec![key(egui::Key::Enter)]);
    let w = ui.app.state.world();
    let k = w.key(ui.app.state.selected().unwrap()).unwrap();
    assert_eq!(w.get::<Name>(k).unwrap().value, "桥墩");
    assert_eq!(w.get::<MeshRenderer>(k).unwrap().model, "builtin://plane");
}

#[test]
#[ignore = "需要 GPU 和 XGC_COMPONENT_PROJECT，只在沙盒场景副本中创建"]
fn creation_at_three_widths() {
    use super::{gpu, EditorApp};
    let root = std::path::PathBuf::from(std::env::var_os("XGC_COMPONENT_PROJECT").unwrap());
    let out = std::env::temp_dir().join("xgc-hierarchy-creation");
    fs::create_dir_all(&out).unwrap();
    for width in [1280, 1440, 1920] {
        let dir = crate::scratch::Scratch::new();
        let mut state = EditorState::load(&root, false).unwrap();
        state.save_project_as(dir.0.join("创建对象")).unwrap();
        state.open_scene("scenes/sandbox.json").unwrap();
        let before = state.world().world_data();
        let mut app = EditorApp::new(state, Default::default());
        let mut frame = gpu::frames(width);
        let shot = |label: &str| out.join(format!("{label}-{width}.png"));
        frame(&mut app, vec![], None);
        let (_, canvas) = frame(&mut app, vec![], None);
        let pos = egui::pos2(106., 322.);
        frame(&mut app, vec![egui::Event::PointerMoved(pos)], None);
        for pressed in [true, false] {
            frame(&mut app, vec![secondary(pos, pressed)], None);
        }
        gpu::press(
            width,
            &mut frame,
            &mut app,
            "New Empty Object",
            Some(&shot("blank")),
        );
        frame(&mut app, vec![], None);
        frame(&mut app, vec![egui::Event::Text("路灯".into())], None);
        gpu::press(width, &mut frame, &mut app, "Cancel", Some(&shot("name")));
        assert_eq!(app.state.world().world_data(), before);
        gpu::press(width, &mut frame, &mut app, "New", None);
        gpu::press(width, &mut frame, &mut app, "Add Model", None);
        gpu::press(width, &mut frame, &mut app, "Box.glb", None);
        let (preview, docked) = frame(&mut app, vec![], None);
        let confirm = text(&preview, "Create Object");
        for _ in 0..5 {
            let (view, area) = frame(&mut app, vec![], None);
            assert_eq!(docked, area);
            assert!(area.height() < canvas.height());
            assert_eq!(text(&view, "Create Object"), confirm);
        }
        gpu::press(
            width,
            &mut frame,
            &mut app,
            "Create Object",
            Some(&shot("model")),
        );
        frame(&mut app, vec![], None);
        let (created, restored) = frame(&mut app, vec![], Some(&shot("created")));
        assert_eq!(canvas, restored);
        text(&created, "Box");
        assert!(app.state.undo().unwrap() && !app.state.can_undo());
        assert_eq!(app.state.world().world_data(), before);
    }
}

#[test]
fn resource_window_create_draft_survives_replacement_close_scene_and_hide() {
    let tmp = model_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    ui.app.add_model(Some("Resources/Box.glb".into()));
    click(&mut ui, "Box");
    ui.frame(vec![egui::Event::Text("桥头 Kit".into())]);
    text(&ui.frame(vec![]), "桥头 Kit");
    ui.app
        .open_resources(crate::resource_ops::Binding::Material, None, None);
    text(&ui.frame(vec![]), "桥头 Kit");
    click(&mut ui, "Close");
    click(&mut ui, "Hide");
    click(&mut ui, "empty");
    assert_eq!(ui.app.state.current_scene(), Some("showcase.json"));
    text(&ui.frame(vec![]), "桥头 Kit");
    click(&mut ui, "Hide");
    super::unsaved::request_close(&mut ui);
    text(&ui.frame(vec![]), "桥头 Kit");
    click(&mut ui, "Hide");
    click(&mut ui, "Model draft");
    click(&mut ui, "Create Object");
    let world = ui.app.state.world();
    let k = world.key(ui.app.state.selected().unwrap()).unwrap();
    assert_eq!(world.get::<Name>(k).unwrap().value, "桥头 Kit");
    assert!(ui.app.state.undo().unwrap());
    assert!(!ui.app.state.can_undo());
}

#[test]
fn object_review_cannot_paste_into_reopened_scene() {
    let tmp = model_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    ui.app.copy_object(EntityId::from_raw(16));
    assert_eq!(ui.app.status.as_deref(), Some("Copied object #16"));
    ui.app.state = EditorState::open(&tmp.0).unwrap();
    let before = ui.app.state.world().world_data();
    let manifest = tmp.0.join("project.xgc");
    let disk = fs::read(&manifest).unwrap();
    ui.app.paste_object();
    assert!(!ui.app.state.can_undo());
    assert_eq!(ui.app.state.world().world_data(), before);
    assert_eq!(fs::read(&manifest).unwrap(), disk);
}

#[test]
fn resource_session_does_not_claim_an_object_for_a_replaced_identity() {
    let tmp = model_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    let manifest = tmp.0.join("project.xgc");
    let disk = fs::read(&manifest).unwrap();
    ui.app.add_model(Some("Resources/Box.glb".into()));
    text(&ui.frame(vec![]), "Resources/Box.glb");
    fs::remove_file(tmp.0.join("Resources/Box.glb.meta")).unwrap();
    ui.app.refresh_assets();
    ui.app.ensure_resources();
    assert_eq!(
        ui.app
            .resources
            .as_ref()
            .unwrap()
            .reference("Resources/Box.glb")
            .unwrap(),
        "Resources/Box.glb"
    );
    click(&mut ui, "Create Object");
    assert!(!ui.app.state.can_undo());
    assert_eq!(fs::read(&manifest).unwrap(), disk);
}
