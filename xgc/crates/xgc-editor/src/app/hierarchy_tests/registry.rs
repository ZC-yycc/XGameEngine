//! 静态注册只授权改工程清单。测试库故意不是可加载模块，真实示例另外用独立副本复核。
mod removal;
use super::{text, unsaved::click, EditorState, HierarchyUi};
use crate::app::first_frame_tests::static_project;
use std::fs;

const METADATA: &str = r#"{"format_version":1,"plugin_id":"test-behaviors","components":[{"id":2147483654,"name":"example.spinner","summary":"旋转","fields":[{"name":"speed","default":0.25,"doc":"速度"}],"behavior":{"callback_id":1,"state_len":0,"hooks":{"update":{"reads":[],"writes":[]}}}}]}"#;

fn fixture() -> (crate::scratch::Scratch, HierarchyUi<'static>) {
    let scratch = static_project();
    let plugins = scratch.0.join("Plugins");
    fs::create_dir_all(&plugins).unwrap();
    fs::write(plugins.join("example.json"), METADATA).unwrap();
    fs::write(plugins.join("example.dll"), b"Not executable").unwrap();
    let state = EditorState::open(scratch.0.join("empty.json")).unwrap();
    let mut ui = HierarchyUi::with_state(state, 1280);
    click(&mut ui, "Window");
    click(&mut ui, "Native Plugins");
    (scratch, ui)
}

#[test]
fn native_registry_review_is_read_only_then_registers_without_execution() {
    let (scratch, mut ui) = fixture();
    let path = scratch.0.join("project.xgc");
    let id = ui.app.state.spawn_entity("Spinner").unwrap();
    let bytes = fs::read(&path).unwrap();
    let before = ui.app.state.world().world_data();
    click(&mut ui, "Review Pair");
    text(&ui.frame(vec![]), "example.spinner");
    assert_eq!(fs::read(&path).unwrap(), bytes);
    click(&mut ui, "Register Plugin");
    assert_eq!(
        xgc_store::load_project(&path).unwrap().native_plugins.len(),
        1
    );
    let state = &mut ui.app.state;
    assert!(state.world().world_data() == before && state.is_dirty() && state.can_undo());
    assert!(state.play(Default::default()).is_err());
    state.add_component(id, "example.spinner").unwrap();
    assert!(state.undo().unwrap());
    assert!(state.world().world_data() == before);
    assert!(state.redo().unwrap());
    state.save().unwrap();
    let reopened = EditorState::open(scratch.0.join("empty.json")).unwrap();
    assert!(reopened.world().world_data() == state.world().world_data());
}

#[test]
fn native_registry_rejects_missing_or_replaced_files_until_reviewed_again() {
    let (scratch, mut ui) = fixture();
    let path = scratch.0.join("project.xgc");
    let bytes = fs::read(&path).unwrap();
    let library = scratch.0.join("Plugins/example.dll");
    click(&mut ui, "Review Pair");
    fs::write(&library, b"Different build").unwrap();
    click(&mut ui, "Register Plugin");
    assert_eq!(fs::read(&path).unwrap(), bytes);
    fs::remove_file(&library).unwrap();
    click(&mut ui, "Review Pair");
    text(&ui.frame(vec![]), "Library missing or unavailable.");
    assert_eq!(fs::read(&path).unwrap(), bytes);
    fs::write(&library, b"New build").unwrap();
    click(&mut ui, "Review Pair");
    click(&mut ui, "Register Plugin");
    assert_eq!(
        xgc_store::load_project(&path).unwrap().native_plugins.len(),
        1
    );
}

#[test]
#[ignore = "需 GPU 和已生成的示例插件。只在独立空白工程登记，绝不装载模块。"]
fn native_registry_empty_project_installs_sample_at_three_widths() {
    use super::{
        gpu::{frames_at, press},
        EditorApp,
    };
    use std::path::PathBuf;
    let output = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    let source = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap()).join("Plugins");
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let tmp = crate::scratch::Scratch::new();
        let root = tmp.0.join("Blank");
        xgc_store::ProjectSession::create(&root, "Empty", &xgc_world::World::new(), &[]).unwrap();
        let plugins = root.join("Plugins");
        fs::create_dir_all(&plugins).unwrap();
        for name in ["behaviors.json", "behaviors.dll"] {
            fs::copy(source.join(name), plugins.join(name)).unwrap();
        }
        let mut app = EditorApp::new(EditorState::open(&root).unwrap(), Default::default());
        app.content_open = Some(false);
        let before = fs::read(root.join("project.xgc")).unwrap();
        let mut frame = frames_at(w, h, std::time::Instant::now);
        for (button, tag) in [
            ("Window", "menu"),
            ("Native Plugins", "pairs"),
            ("Review Pair", "review"),
            ("Dock Right", "right"),
            ("Register Plugin", "registered"),
            ("Close", ""),
            ("Window", ""),
            ("Native Plugins", "reopen"),
        ] {
            press(w, &mut frame, &mut app, button, None);
            if tag.is_empty() {
                continue;
            }
            frame(&mut app, vec![], None);
            let (render, _) = frame(
                &mut app,
                vec![],
                Some(&output.join(format!("{tag}-{w}.png"))),
            );
            if matches!(tag, "review" | "right") {
                text(&render, "behaviors.spinner");
                assert_eq!(fs::read(root.join("project.xgc")).unwrap(), before);
            }
        }
        assert_eq!(
            xgc_store::load_project(&root.join("project.xgc"))
                .unwrap()
                .native_plugins
                .len(),
            1
        );
        let id = app.state.spawn_entity("Spinner").unwrap();
        app.state.add_component(id, "behaviors.spinner").unwrap();
        assert!(app.state.play(app.play_trust).is_err());
        app.state.save().unwrap();
        let state = EditorState::open(&root).unwrap();
        assert!(state.world().world_data() == app.state.world().world_data());
    }
}

#[test]
fn native_registry_locates_a_conflicting_component_before_writing() {
    let (scratch, mut ui) = fixture();
    click(&mut ui, "Review Pair");
    click(&mut ui, "Register Plugin");
    let path = scratch.0.join("project.xgc");
    let bytes = fs::read(&path).unwrap();
    let other = METADATA
        .replace("test-behaviors", "test-other")
        .replace("example.spinner", "example.other");
    fs::write(scratch.0.join("Plugins/other.json"), other).unwrap();
    fs::write(scratch.0.join("Plugins/other.dll"), b"Another").unwrap();
    click(&mut ui, "Rescan");
    click(&mut ui, "Review Pair");
    text(
        &ui.frame(vec![]),
        "Component ID 2147483654 belongs to example.spinner.",
    );
    assert_eq!(fs::read(path).unwrap(), bytes);
}

#[test]
fn native_registry_preserves_both_ends_of_window_menu_at_720p() {
    let scratch = static_project();
    let state = EditorState::open(scratch.0.join("empty.json")).unwrap();
    let mut ui = HierarchyUi::with_state(state, 1280);
    click(&mut ui, "Window");
    ui.frame(vec![]);
    let render = ui.frame(vec![]);
    for label in [
        "Scene",
        "Game",
        "Native Plugins",
        "Build Profiles",
        "Play Log",
    ] {
        assert!(
            render.shapes.iter().any(|item| {
                let eframe::egui::epaint::Shape::Text(shape) = &item.shape else {
                    return false;
                };
                let rect = shape.galley.rect.translate(shape.pos.to_vec2());
                shape.galley.text() == label
                    && rect.left() > 820.
                    && rect.top() >= 0.
                    && rect.bottom() <= 720.
                    && item.clip_rect.contains_rect(rect)
            }),
            "菜单条目不可达 {label}"
        );
    }
}
