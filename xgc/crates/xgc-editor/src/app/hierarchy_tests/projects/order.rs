//! 场景顺序只影响关卡索引，启动入口和已登记文件独立于排序。
use super::*;
use xgc_store::{save_project, SceneCatalog};

const ENTRY: &str = "levels/启航.json";
const SECOND: &str = "levels/河谷.json";
const LAST: &str = "levels/海港.json";
const EXTRA: &str = "levels/尾声.json";

fn fixture() -> Scratch {
    let project = Scratch::new();
    create_fixture(&project.0);
    project
}

fn create_fixture(root: &Path) {
    xgc_store::ProjectSession::create(root, "Board", EditorState::demo().world(), &[]).unwrap();

    xgc_store::save_world(
        &root.join("empty.json"),
        &xgc_world::World::new().world_data(),
    )
    .unwrap();
    let path = root.join("project.xgc");
    let mut manifest = load_project(&path).unwrap();
    let worlds = ["scenes/Board.json", "empty.json", "port.json", "end.json"];
    for name in &worlds[2..] {
        fs::copy(root.join("empty.json"), root.join(name)).unwrap();
    }
    let mut catalog = SceneCatalog::from_world_paths(ENTRY, worlds);
    for (row, scene) in catalog.files.iter_mut().zip([ENTRY, SECOND, LAST, EXTRA]) {
        row.scene = scene.into();
    }
    catalog.build_order = [ENTRY, SECOND, LAST].map(String::from).to_vec();
    manifest.scene_catalog = catalog;
    save_project(&path, &manifest).unwrap();
}

fn drag(ui: &mut HierarchyUi<'_>, from: &str, to: &str, offset: f32) -> egui::Pos2 {
    ui.frame(vec![]);
    let screen = ui.frame(vec![]);
    let start = text(&screen, from);
    let end = text(&screen, to) + egui::vec2(0., offset);
    ui.frame(vec![egui::Event::PointerMoved(start)]);
    ui.button(start, true);
    for i in 1..=7 {
        ui.frame(vec![egui::Event::PointerMoved(
            start + (end - start) * (i as f32 / 7.),
        )]);
    }
    end
}

#[test]
fn dropping_startup_at_the_end_changes_indices_only_after_save() {
    let tmp = fixture();
    let path = tmp.0.join("project.xgc");
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    click(&mut ui, "Entity");
    // 分配新实体会预留 ID，比较从有草稿时开始。
    let original = fs::read(&path).unwrap();
    let before = ui.app.state.world().world_data();
    click(&mut ui, "Scenes");
    let release = drag(&mut ui, ENTRY, LAST, 6.);
    assert!(!ui.app.windows.pending_order());
    ui.button(release, false);
    assert!(ui.app.windows.pending_order(), "跨行拖动未改变草稿顺序");
    let screen = ui.frame(vec![]);
    assert!(text(&screen, ENTRY).y > text(&screen, LAST).y);
    assert_eq!(fs::read(&path).unwrap(), original);
    click(&mut ui, "Save Settings");
    let saved = load_project(&path).unwrap().scene_catalog;
    assert_eq!(saved.entry_scene, ENTRY);
    assert_eq!(saved.build_order, [SECOND, LAST, ENTRY]);
    assert_eq!(saved.files.len(), 4);
    assert_eq!(ui.app.state.world().world_data(), before);
    assert!(ui.app.state.is_dirty() && ui.app.state.can_undo());
    assert_eq!(
        EditorState::open(&tmp.0).unwrap().current_scene(),
        Some("scenes/Board.json")
    );
}

#[test]
fn preview_and_escape_preserve_the_previous_draft() {
    let tmp = fixture();
    let path = tmp.0.join("project.xgc");
    let original = fs::read(&path).unwrap();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1440);
    click(&mut ui, "Scenes");
    enter(&mut ui, "另一关");
    let end = drag(&mut ui, LAST, ENTRY, -6.);
    text(&ui.frame(vec![]), "Esc to cancel");
    ui.frame(vec![egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }]);
    ui.button(end, false);
    let screen = ui.frame(vec![]);
    assert!(text(&screen, ENTRY).y < text(&screen, LAST).y);
    text(&screen, "另一关");
    click(&mut ui, "Cancel");
    assert_eq!(fs::read(&path).unwrap(), original);
}

#[test]
fn unindexed_startup_remains_in_the_package() {
    let tmp = fixture();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    click(&mut ui, "Scenes");
    click(&mut ui, "Exclude");
    let screen = ui.frame(vec![]);
    text(&screen, "4 in package");
    text(&screen, "2 indexed");
    text(&screen, "By name");
    assert!((text(&screen, "Startup").y - text(&screen, ENTRY).y).abs() < 5.);
    click(&mut ui, "Save Settings");
    let catalog = load_project(&tmp.0.join("project.xgc"))
        .unwrap()
        .scene_catalog;
    assert_eq!(catalog.entry_scene, ENTRY);
    assert_eq!(catalog.build_order, [SECOND, LAST]);
    assert_eq!(catalog.files.len(), 4);
}
#[test]
fn dropping_outside_indexed_rows_does_not_change_the_catalog() {
    let tmp = fixture();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    click(&mut ui, "Scenes");
    for (from, to) in [
        (LAST, EXTRA),
        (ENTRY, "Perspective"),
        (SECOND, SECOND),
        (EXTRA, ENTRY),
    ] {
        let end = drag(&mut ui, from, to, 4.);
        ui.button(end, false);
        assert!(!ui.app.windows.pending_order(), "{from} -> {to}");
    }
    let end = drag(&mut ui, LAST, ENTRY, -5.);
    ui.button(end, false);
    assert!(ui.app.windows.pending_order());
    click(&mut ui, "Hide");
    click(&mut ui, "Scene List draft");
    let screen = ui.frame(vec![]);
    assert!(text(&screen, LAST).y < text(&screen, ENTRY).y);
    click(&mut ui, "Cancel");
    assert!(!ui.app.windows.pending_order());
}

#[test]
fn conflicting_catalog_does_not_replace_a_drag_or_the_other_entry() {
    let tmp = fixture();
    let path = tmp.0.join("project.xgc");
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    click(&mut ui, "Scenes");
    let end = drag(&mut ui, LAST, ENTRY, -5.);
    ui.button(end, false);
    let mut other = load_project(&path).unwrap();
    other.scene_catalog.entry_scene = SECOND.into();
    save_project(&path, &other).unwrap();
    let original = fs::read(&path).unwrap();
    click(&mut ui, "Save Settings");
    let screen = ui.frame(vec![]);
    text(&screen, "Project changed on disk. Reopen it before saving.");
    assert!(text(&screen, LAST).y < text(&screen, ENTRY).y);
    assert!(ui.app.windows.pending_order());
    click(&mut ui, "Cancel");
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(
        EditorState::open(&tmp.0).unwrap().current_scene(),
        Some("empty.json")
    );
}

#[test]
fn edge_scroll_reaches_the_last_index_in_one_drag() {
    scroll_to_last(false);
}

#[test]
fn edge_scroll_keeps_the_visible_target_when_hover_moves_after_release() {
    scroll_to_last(true);
}

fn scroll_to_last(move_after: bool) {
    let tmp = fixture();
    let path = tmp.0.join("project.xgc");
    let mut manifest = load_project(&path).unwrap();
    for index in 0..22 {
        let key = format!("Stage-{index}.json");
        fs::copy(tmp.0.join("empty.json"), tmp.0.join(&key)).unwrap();
        manifest.scene_catalog.files.push(xgc_store::SceneFile {
            scene: key.clone(),
            world: key.clone(),
        });
        manifest.scene_catalog.build_order.push(key);
    }
    save_project(&path, &manifest).unwrap();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    click(&mut ui, "Scenes");
    let screen = ui.frame(vec![]);
    let start = text(&screen, ENTRY);
    assert!(visible_text(&screen, "Stage-21.json").is_none());
    ui.frame(vec![egui::Event::PointerMoved(start)]);
    ui.button(start, true);
    let edge = egui::pos2(start.x, 686.);
    let mut end = None;
    for _ in 0..220 {
        let screen = ui.frame(vec![egui::Event::PointerMoved(edge)]);
        if let Some(pos) = visible_text(&screen, "Stage-21.json").filter(|p| p.y < 678.) {
            end = Some(pos + egui::vec2(0., 5.));
            break;
        }
    }
    let end = end.expect("拖到滚动区下缘仍看不到末项");
    ui.frame(vec![egui::Event::PointerMoved(end)]);
    if move_after {
        let hover = egui::pos2(22., 55.);
        ui.frame(vec![
            super::super::gpu::pointer(end, false),
            egui::Event::PointerMoved(hover),
        ]);
        assert_eq!(ui.ctx.pointer_hover_pos(), Some(hover));
    } else {
        ui.button(end, false);
    }
    click(&mut ui, "Save Settings");
    let saved = load_project(&path).unwrap().scene_catalog;
    assert_eq!(saved.build_order.last().unwrap(), ENTRY);
    assert_eq!(saved.entry_scene, ENTRY);
}
#[test]
#[ignore = "需要 GPU，另用 XGC_ORDER_OUTPUT 指定空目录，保留四个场景做打包复验"]
fn scene_drag_at_three_sizes() {
    use super::super::gpu::{frames_at, pointer, press};
    use crate::app::EditorApp;
    use std::path::PathBuf;
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    let generated = PathBuf::from(std::env::var_os("XGC_ORDER_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let root = generated.join(format!("航路 {width}"));
        fs::create_dir(&root).unwrap();
        create_fixture(&root);
        let original = fs::read(root.join("project.xgc")).unwrap();
        let mut app = EditorApp::new(EditorState::open(&root).unwrap(), Default::default());
        let mut frame = frames_at(width, height, std::time::Instant::now);
        let shot = |name: &str| out.join(format!("scene-{name}-{width}.png"));
        press(width, &mut frame, &mut app, "Scenes", None);
        frame(&mut app, vec![], None);
        let screen = frame(&mut app, vec![], Some(&shot("list"))).0;
        let start = text(&screen, ENTRY);
        let end = text(&screen, LAST) + egui::vec2(0., 6.);
        frame(&mut app, vec![egui::Event::PointerMoved(start)], None);
        frame(&mut app, vec![pointer(start, true)], None);
        for i in 1..=6 {
            frame(
                &mut app,
                vec![egui::Event::PointerMoved(
                    start + (end - start) * (i as f32 / 6.),
                )],
                None,
            );
        }
        let screen = frame(&mut app, vec![], Some(&shot("preview"))).0;
        text(&screen, "Esc to cancel");
        assert!(!app.windows.pending_order());
        frame(&mut app, vec![pointer(end, false)], None);
        assert!(app.windows.pending_order());
        press(
            width,
            &mut frame,
            &mut app,
            "Dock Right",
            Some(&shot("drop")),
        );
        press(width, &mut frame, &mut app, "Maximize", Some(&shot("side")));
        press(width, &mut frame, &mut app, "Restore", Some(&shot("max")));
        press(width, &mut frame, &mut app, "Dock Bottom", None);
        assert_eq!(fs::read(root.join("project.xgc")).unwrap(), original);
        press(width, &mut frame, &mut app, "Save Settings", None);
        let file = root.join("project.xgc");
        let settings = load_project(&file).unwrap().scene_catalog;
        assert_eq!(settings.entry_scene, ENTRY);
        assert_eq!(settings.build_order, [SECOND, LAST, ENTRY]);
        press(width, &mut frame, &mut app, "Scenes", None);
        let screen = frame(&mut app, vec![], None).0;
        let startup = text(&screen, ENTRY);
        let mut pos = text(&screen, "Exclude");
        pos.y = startup.y;
        frame(&mut app, vec![egui::Event::PointerMoved(pos)], None);
        for down in [true, false] {
            frame(&mut app, vec![pointer(pos, down)], None);
        }
        press(
            width,
            &mut frame,
            &mut app,
            "Save Settings",
            Some(&shot("unindexed")),
        );
        let settings = load_project(&file).unwrap().scene_catalog;
        assert_eq!(settings.entry_scene, ENTRY);
        assert_eq!(settings.build_order, [SECOND, LAST]);
        assert_eq!(settings.files.len(), 4);
        assert_eq!(
            EditorState::open(&root).unwrap().current_scene(),
            Some("scenes/Board.json")
        );
    }
}

#[test]
fn project_guard_scene_draft_cannot_write_to_another_open_session() {
    let tmp = fixture();
    let path = tmp.0.join("project.xgc");
    let before = fs::read(&path).unwrap();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    click(&mut ui, "Scenes");
    enter(&mut ui, "另一关");
    ui.app.state = EditorState::open(&tmp.0).unwrap();
    click(&mut ui, "Save and Add");
    assert!(
        fs::read(&path).unwrap() == before,
        "重开后沿用了之前的场景登记决定"
    );
    assert!(!tmp.0.join("scenes/另一关.json").exists());
    assert!(ui.app.windows.pending_order());
}

#[test]
fn project_guard_drag_cannot_reorder_a_reopened_list() {
    let tmp = fixture();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    click(&mut ui, "Scenes");
    let end = drag(&mut ui, ENTRY, LAST, 6.);
    text(&ui.frame(vec![]), "Esc to cancel");
    ui.app.windows.close(crate::app::windows::Tab::Scenes);
    ui.app.request_scene_manager();
    ui.frame(vec![]);
    ui.button(end, false);
    assert!(
        !ui.app.windows.pending_order(),
        "旧拖动改变了重新打开的顺序"
    );
    let end = drag(&mut ui, ENTRY, LAST, 6.);
    ui.button(end, false);
    assert!(ui.app.windows.pending_order());
}

#[test]
fn project_guard_in_session_changes_cannot_be_overwritten_by_an_old_order() {
    let tmp = fixture();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    click(&mut ui, "Scenes");
    click(&mut ui, "Exclude");
    let order = [LAST.to_owned(), ENTRY.to_owned()];
    ui.app
        .state
        .project
        .as_mut()
        .unwrap()
        .edit_scenes(SECOND, &order, None)
        .unwrap();
    let path = tmp.0.join("project.xgc");
    let before = fs::read(&path).unwrap();
    click(&mut ui, "Save Settings");
    assert!(
        fs::read(&path).unwrap() == before,
        "旧场景列表覆盖了同一会话刚保存的新入口"
    );
    assert!(ui.app.windows.pending_order());
}
