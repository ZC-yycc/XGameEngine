//! 从属性栏实际入口检验组件搜索、提交、取消与撤销。
use super::{egui, key, seed, text, unsaved::click, visible_text, HierarchyUi};

fn fixture(width: u32) -> HierarchyUi<'static> {
    let (world, first, _) = seed();
    let mut ui = HierarchyUi::new(world, width);
    ui.app.state.select(Some(first));
    ui.frame(vec![]);
    ui
}

fn open(ui: &mut HierarchyUi<'_>) {
    click(ui, "Add Component");
    ui.frame(vec![]);
    text(&ui.frame(vec![]), "Find a component or category");
}

#[test]
fn component_search_adds_once_and_reveals_the_result() {
    for width in [1280, 1440, 1920] {
        let mut ui = fixture(width);
        ui.app.field_query = "parent".into();
        let before = ui.app.state.world().world_data();
        let pos = text(&ui.frame(vec![]), "Inspector");
        open(&mut ui);
        ui.frame(vec![egui::Event::Text(" VeLo ".into())]);
        let result = ui.frame(vec![]);
        text(&result, "core.velocity");
        assert!(visible_text(&result, "render.mesh").is_none());
        assert_eq!(before, ui.app.state.world().world_data());
        assert!(!ui.app.state.can_undo());
        ui.frame(vec![key(egui::Key::Enter)]);
        assert!(ui.app.prompt.is_none());
        let result = ui.frame(vec![]);
        text(&result, "core.velocity");
        assert_eq!(pos, text(&result, "Inspector"));
        assert!(ui.app.state.undo().unwrap());
        assert_eq!(before, ui.app.state.world().world_data());
        assert!(!ui.app.state.can_undo());
        assert!(ui.app.state.redo().unwrap());
        text(&ui.frame(vec![]), "core.velocity");
    }
}

#[test]
fn component_search_empty_cancel_and_existing_are_read_only() {
    let mut ui = fixture(1280);
    let before = ui.app.state.world().world_data();
    ui.app.field_query = "parent".into();
    for (term, expected) in [
        ("unlisted", "No components found"),
        ("core.name", "Added"),
        ("core", "core.velocity"),
    ] {
        open(&mut ui);
        ui.frame(vec![egui::Event::Text(term.into())]);
        text(&ui.frame(vec![]), expected);
        ui.frame(vec![key(egui::Key::Enter)]);
        assert!(ui.app.prompt.is_some());
        ui.frame(vec![key(egui::Key::Escape)]);
        assert!(ui.app.prompt.is_none());
        assert_eq!(ui.app.field_query, "parent");
        assert_eq!(before, ui.app.state.world().world_data());
        assert!(!ui.app.state.can_undo());
    }
    open(&mut ui);
    ui.frame(vec![egui::Event::Text("mesh".into())]);
    click(&mut ui, "render.mesh");
    assert!(ui.app.prompt.is_none());
    text(&ui.frame(vec![]), "render.mesh");
}

#[test]
fn component_search_cannot_follow_selection_or_edit_in_play() {
    let mut ui = fixture(1440);
    let before = ui.app.state.world().world_data();
    open(&mut ui);
    ui.frame(vec![egui::Event::Text("mesh".into())]);
    ui.app.state.select(Some(super::EntityId::from_raw(0)));
    ui.frame(vec![key(egui::Key::Enter)]);
    assert!(ui.app.prompt.is_none());
    assert_eq!(before, ui.app.state.world().world_data());
    click(&mut ui, "Play");
    assert!(ui.app.state.is_playing());
    ui.app.state.select(Some(super::EntityId::from_raw(0)));
    // 试玩中该位置换成只读对照。未暂停时也不能误入对照或打开组件选择。
    assert!(super::visible_text(&ui.frame(vec![]), "Add Component").is_none());
    click(&mut ui, "Compare");
    assert!(ui.app.comparison.is_none());
    assert_eq!(before, ui.app.state.world().world_data());
    assert!(ui.app.prompt.is_none());
    assert!(!ui.app.state.can_undo());
}

#[test]
#[ignore = "只读打开 XGC_COMPONENT_PROJECT 指定的 XGame，需 wgpu，串行执行"]
fn component_picker_at_three_widths() {
    use super::{gpu, EditorApp, EditorState, EntityId};
    let root = std::path::PathBuf::from(std::env::var_os("XGC_COMPONENT_PROJECT").unwrap());
    let out = std::env::temp_dir().join("xgc-component-picker");
    std::fs::create_dir_all(&out).unwrap();
    for width in [1280, 1440, 1920] {
        let mut app = EditorApp::new(EditorState::load(&root, false).unwrap(), Default::default());
        app.state.select(Some(EntityId::from_raw(25)));
        let before = app.state.world().world_data();
        let mut frame = gpu::frames(width);
        gpu::press(width, &mut frame, &mut app, "Add Component", None);
        for (tag, query, expected) in [
            ("open", "", "Find a component or category"),
            ("filter", "render", "render.material"),
            ("empty", "zzz", "No components found"),
        ] {
            if !query.is_empty() {
                frame(&mut app, vec![egui::Event::Text(query.into())], None);
            }
            let (start, _) = frame(&mut app, vec![], None);
            let anchor = text(&start, "Cancel");
            for _ in 0..24 {
                let (result, _) = frame(&mut app, vec![], None);
                assert_eq!(text(&result, "Cancel"), anchor);
            }
            let path = out.join(format!("{tag}-{width}.png"));
            let (result, _) = frame(&mut app, vec![], Some(&path));
            text(&result, expected);
        }
        frame(&mut app, vec![key(egui::Key::Escape)], None);
        assert!(app.prompt.is_none());
        assert_eq!(app.state.world().world_data(), before);
        assert!(!app.state.can_undo());
    }
}

#[test]
fn structure_session_picker_cannot_commit_after_reselection() {
    let mut ui = fixture(1440);
    let state = &ui.app.state;
    let before = state.world().world_data();
    let first = state.inspected().unwrap();
    open(&mut ui);
    ui.frame(vec![egui::Event::Text("velo".into())]);
    text(&ui.frame(vec![]), "core.velocity");
    ui.app.state.select(None);
    ui.app.state.select(Some(first));
    ui.frame(vec![key(egui::Key::Enter)]);
    assert!(
        ui.app.state.world().world_data() == before,
        "旧回车写入了重选对象"
    );
    assert!(ui.app.prompt.is_none());
    assert!(!ui.app.state.can_undo());
}
