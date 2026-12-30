//! 移除只修改插件登记，不删磁盘文件。快照令牌绑定原声明，确认前重读关联文件。
use super::{click, fixture, text, EditorState, HierarchyUi};
use std::{fs, path::Path};

fn registered() -> (crate::scratch::Scratch, HierarchyUi<'static>) {
    let (tmp, mut ui) = fixture();
    click(&mut ui, "Review Pair");
    click(&mut ui, "Register Plugin");
    assert_eq!(count(&tmp.0), 1);
    (tmp, ui)
}
fn count(root: &Path) -> usize {
    xgc_store::load_project(&root.join("project.xgc"))
        .unwrap()
        .native_plugins
        .len()
}

#[test]
fn native_removal_unreferenced_only_edits_manifest_preserves_draft_and_files() {
    let (tmp, mut ui) = registered();
    let id = ui.app.state.spawn_entity("Draft").unwrap();
    let data = ui.app.state.world().world_data();
    let old = fs::read(tmp.0.join("empty.json")).unwrap();
    click(&mut ui, "Check Usage");
    text(&ui.frame(vec![]), "No component references found.");
    assert_eq!(count(&tmp.0), 1);
    click(&mut ui, "Unregister Plugin");
    assert_eq!(count(&tmp.0), 0);
    assert_eq!(fs::read(tmp.0.join("empty.json")).unwrap(), old);
    assert_eq!(
        fs::read(tmp.0.join("Plugins/example.dll")).unwrap(),
        b"Not executable"
    );
    let state = &mut ui.app.state;
    assert!(state.is_dirty() && state.world().world_data() == data);
    assert!(state.add_component(id, "example.spinner").is_err());
    assert!(state.undo().unwrap());
    assert!(state.redo().unwrap());
    state.save().unwrap();
    assert!(
        EditorState::open(tmp.0.join("empty.json"))
            .unwrap()
            .world()
            .world_data()
            == data
    );
}

#[test]
fn native_removal_blocks_late_draft_and_redo_references() {
    let (tmp, mut ui) = registered();
    let id = ui.app.state.spawn_entity("Spinner").unwrap();
    click(&mut ui, "Check Usage");
    ui.app.state.add_component(id, "example.spinner").unwrap();
    click(&mut ui, "Unregister Plugin");
    assert_eq!(count(&tmp.0), 1);
    text(&ui.frame(vec![]), "Current draft");
    ui.app.state.undo().unwrap();
    click(&mut ui, "Check Usage");
    text(&ui.frame(vec![]), "Redo history");
    click(&mut ui, "Unregister Plugin");
    assert_eq!(count(&tmp.0), 1);
    assert!(ui.app.state.redo().unwrap());
}

#[test]
fn native_removal_rechecks_other_scene_and_prefab_after_review() {
    let (tmp, mut ui) = registered();
    let path = tmp.0.join("project.xgc");
    let entry = xgc_store::load_project(&path)
        .unwrap()
        .scene_catalog
        .entry_scene;
    let mut other = EditorState::open(&tmp.0).unwrap();
    let id = other.spawn_entity("Other scene").unwrap();
    other.add_component(id, "example.spinner").unwrap();
    let dir = tmp.0.join("Prefabs");
    fs::create_dir_all(&dir).unwrap();
    click(&mut ui, "Check Usage");
    other.save().unwrap();
    // 预制资产只包含新对象。示例场景另有场景专属的实例来源。
    let mut world = other.world().world_data();
    world.entities.retain(|e| e.id == id);
    xgc_store::save_prefab(
        &dir.join("Spinner.prefab.json"),
        &xgc_store::PrefabDefinition::Flat { world },
    )
    .unwrap();
    click(&mut ui, "Unregister Plugin");
    assert_eq!(count(&tmp.0), 1);
    let frame = ui.frame(vec![]);
    text(&frame, &entry);
    text(&frame, "Prefabs/Spinner.prefab.json");
    text(&frame, "example.spinner");
    assert!(EditorState::open(&tmp.0).is_ok());
}

#[test]
fn native_removal_refuses_unreadable_scene_until_fresh_review() {
    let (tmp, mut ui) = registered();
    let scene = tmp.0.join("empty.json");
    let bytes = fs::read(&scene).unwrap();
    click(&mut ui, "Check Usage");
    fs::write(&scene, b"{").unwrap();
    click(&mut ui, "Unregister Plugin");
    assert_eq!(count(&tmp.0), 1);
    text(&ui.frame(vec![]), "empty.json");
    fs::write(&scene, bytes).unwrap();
    click(&mut ui, "Check Usage");
    click(&mut ui, "Unregister Plugin");
    assert_eq!(count(&tmp.0), 0);
}
#[test]
#[ignore = "需 GPU 和 XGC_WINDOWS_OUTPUT，临时工程中的真实场景与历史引用。"]
fn native_removal_usage_at_three_widths() {
    use super::super::{
        gpu::{frames_at, press},
        EditorApp,
    };
    use std::path::PathBuf;
    let output = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let (tmp, mut editor) = registered();
        let id = editor.app.state.spawn_entity("Spinner").unwrap();
        editor
            .app
            .state
            .add_component(id, "example.spinner")
            .unwrap();
        editor.app.state.save().unwrap();
        let path = tmp.0.join("project.xgc");
        let before = fs::read(&path).unwrap();
        let mut app = EditorApp::new(
            EditorState::open(tmp.0.join("empty.json")).unwrap(),
            Default::default(),
        );
        app.content_open = Some(false);
        let mut frame = frames_at(w, h, std::time::Instant::now);
        for (control, tag) in [
            ("Window", ""),
            ("Native Plugins", ""),
            ("Check Usage", "blocked"),
            ("Dock Right", "used"),
            ("Unregister Plugin", "kept"),
        ] {
            press(w, &mut frame, &mut app, control, None);
            if tag.is_empty() {
                continue;
            }
            frame(&mut app, vec![], None);
            let (render, _) = frame(
                &mut app,
                vec![],
                Some(&output.join(format!("{tag}-{w}.png"))),
            );
            text(&render, "empty.json");
            text(&render, "Current draft");
            assert_eq!(fs::read(&path).unwrap(), before);
        }

        let (second, _ui) = registered();
        let mut clean = EditorApp::new(EditorState::open(&second.0).unwrap(), Default::default());
        clean.content_open = Some(false);
        let mut frame = frames_at(w, h, std::time::Instant::now);
        for (control, tag) in [
            ("Window", ""),
            ("Native Plugins", ""),
            ("Check Usage", "free"),
            ("Unregister Plugin", "removed"),
        ] {
            press(w, &mut frame, &mut clean, control, None);
            if tag.is_empty() {
                continue;
            }
            frame(&mut clean, vec![], None);
            let (render, _) = frame(
                &mut clean,
                vec![],
                Some(&output.join(format!("{tag}-{w}.png"))),
            );
            if tag == "free" {
                text(&render, "No component references found.");
            }
        }
        assert_eq!(count(&second.0), 0);
        assert!(second.0.join("Plugins/example.json").exists());
    }
}

#[test]
fn native_removal_checks_clipboard_and_variant_operations() {
    let (tmp, mut ui) = registered();
    let id = ui.app.state.spawn_entity("Spin").unwrap();
    ui.app.state.add_component(id, "example.spinner").unwrap();
    ui.app.copy_object(Some(id));
    ui.app.state.undo().unwrap();
    ui.app.state.spawn_entity("New branch").unwrap();
    let folder = tmp.0.join("Overrides");
    fs::create_dir_all(&folder).unwrap();
    let variant = xgc_store::PrefabDefinition::Variant {
        base: "guid://0123456789abcdef0123456789abcdef".into(),
        structure: vec![xgc_store::PrefabOp::RemoveComponent {
            source_id: id,
            component: xgc_reflect::ComponentId(2147483654),
        }],
        overrides: vec![],
    };
    xgc_store::save_prefab(&folder.join("StillUsed.prefab.json"), &variant).unwrap();
    click(&mut ui, "Check Usage");
    let screen = ui.frame(vec![]);
    text(&screen, "Scene clipboard");
    text(&screen, "Overrides/StillUsed.prefab.json");
    click(&mut ui, "Unregister Plugin");
    assert_eq!(count(&tmp.0), 1);
    ui.app.paste_object();
    assert!(ui
        .app
        .state
        .world()
        .world_data()
        .entities
        .iter()
        .flat_map(|e| &e.components)
        .any(|c| c.component.0 == 2147483654));
}

#[test]
fn native_removal_prevents_rechecking_old_log_against_a_different_catalog() {
    let (tmp, mut ui) = registered();
    click(&mut ui, "Play");
    click(&mut ui, "Play Log");
    click(&mut ui, "Plugin Trust");
    let record = click(&mut ui, "Copy Report").platform_output.copied_text;
    assert!(
        record.contains("Plugin files match") && record.contains("example.dll"),
        "{record}"
    );
    click(&mut ui, "Window");
    click(&mut ui, "Native Plugins");
    click(&mut ui, "Check Usage");
    click(&mut ui, "Unregister Plugin");
    assert_eq!(count(&tmp.0), 0);
    click(&mut ui, "Play Log");
    click(&mut ui, "Verify Again");
    let changed = click(&mut ui, "Copy Report").platform_output.copied_text;
    assert!(
        changed.contains("Plugin declarations changed") && !changed.contains("Plugin files match"),
        "{changed}"
    );
    assert!(changed.contains("example.dll"), "拒载时的文件身份必须保留");
}
