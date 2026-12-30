//! 从 XGame 的 Pillar 逐成员还原，不允许以第一项的值替换整组。
use super::{click, global, id, local, text, visible_text, EditorState, HierarchyUi};
use crate::app::hierarchy_tests::apply::pillar;
use std::fs;

const PATH: &str = "Prefabs/Pillar.prefab.json";

fn open_positions(ui: &mut HierarchyUi<'_>) {
    ui.app.state.select_many(vec![id(23), id(24)]);
    click(ui, "position (m)");
    click(ui, "Compare Prefabs");
}

#[test]
fn mixed_prefab_different_members_revert_once_undo_and_reopen() {
    let (project, mut ui) = pillar();
    let source = project.0.join(PATH);
    let mut json: serde_json::Value = serde_json::from_slice(&fs::read(&source).unwrap()).unwrap();
    let y =
        &mut json["payload"]["world"]["entities"][2]["components"][0]["fields"][0][1]["value"][1];
    assert!((y.as_f64().unwrap() - 1.2).abs() < 1e-5);
    *y = serde_json::json!(2.5);
    let asset = serde_json::to_vec(&json).unwrap();
    fs::write(source, &asset).unwrap();
    let original = [local(&ui.app.state, 23), [0., 2.5, 0.]];
    for n in [23, 24] {
        ui.app
            .state
            .set_entity_position(id(n), [3., 4., 5.])
            .unwrap();
    }
    let before = ui.app.state.world().world_data();
    open_positions(&mut ui);
    text(&ui.frame(vec![]), "2 of 2 differ");
    assert!(ui.app.state.world().world_data() == before);
    click(&mut ui, "Revert Field");
    let check = |state: &EditorState| {
        assert_eq!([23, 24].map(|n| local(state, n)), original);
        for (n, value) in [23, 24].into_iter().zip(original) {
            let parent = global(state, n - 1);
            assert_eq!(
                global(state, n),
                std::array::from_fn(|i| parent[i] + value[i])
            );
        }
    };
    check(&ui.app.state);
    assert_eq!(ui.app.state.group(), [id(23), id(24)]);
    click(&mut ui, "Undo");
    assert!(ui.app.state.world().world_data() == before);
    click(&mut ui, "Redo");
    click(&mut ui, "Save");
    check(&EditorState::open(&project.0).unwrap());
    assert_eq!(fs::read(project.0.join(PATH)).unwrap(), asset);
}

#[test]
fn mixed_prefab_recheck_disk_before_writing_and_recover_without_partial_changes() {
    let (project, mut ui) = pillar();
    let asset = project.0.join(PATH);
    let original = fs::read(&asset).unwrap();
    ui.app
        .state
        .set_entity_position(id(23), [1., 2., 3.])
        .unwrap();
    let before = ui.app.state.world().world_data();
    open_positions(&mut ui);
    text(&ui.frame(vec![]), "1 of 2 differ");
    fs::write(&asset, b"broken").unwrap();
    click(&mut ui, "Revert Field");
    assert!(ui.app.state.world().world_data() == before);
    let view = ui.frame(vec![]);
    assert!(visible_text(&view, "Revert Field").is_none());
    fs::write(asset, original).unwrap();
    click(&mut ui, "Refresh Sources");
    click(&mut ui, "Revert Field");
    assert_ne!(local(&ui.app.state, 23), [1., 2., 3.]);
    click(&mut ui, "Undo");
    assert!(ui.app.state.world().world_data() == before);
}
#[test]
fn mixed_prefab_two_instances_change_names_only_from_reviewed_sources() {
    use xgc_world::{Component, Name, Value};
    let (project, mut ui) = pillar();
    let source = project.0.join(PATH);
    let second = ui
        .app
        .state
        .instantiate_prefab_file(&source, Some([8., 0., 0.]))
        .unwrap();
    for entity in [id(23), second] {
        ui.app
            .state
            .edit_field(entity, Name::ID.0, "value", Value::String("作者".into()))
            .unwrap();
    }
    ui.app.state.select_many(vec![id(23), second]);
    let before = ui.app.state.world().world_data();
    click(&mut ui, "Search common properties");
    ui.frame(vec![super::egui::Event::Text("core.name".into())]);
    click(&mut ui, "value");
    click(&mut ui, "Compare Prefabs");
    text(&ui.frame(vec![]), "2 of 2 differ");
    fs::write(
        &source,
        fs::read_to_string(&source)
            .unwrap()
            .replace("Middle", "柱子"),
    )
    .unwrap();
    click(&mut ui, "Revert Field");
    assert!(ui.app.state.world().world_data() == before);
    click(&mut ui, "Refresh Sources");
    text(&ui.frame(vec![]), "柱子");
    click(&mut ui, "Revert Field");
    let name = |id| {
        ui.app
            .state
            .world()
            .get_field(id, Name::ID, "value")
            .unwrap()
    };
    assert_eq!(name(id(23)), Value::String("柱子".into()));
    assert_eq!(name(second), Value::String("Pillar".into()));
    assert_eq!(local(&ui.app.state, second.raw()), [8., 0., 0.]);
    click(&mut ui, "Undo");
    assert!(ui.app.state.world().world_data() == before);
}

#[test]
fn mixed_prefab_missing_link_is_blocked_and_selection_change_closes_preview() {
    let (_project, mut ui) = pillar();
    ui.app.state.select_many(vec![id(23), id(13)]);
    click(&mut ui, "position (m)");
    click(&mut ui, "Compare Prefabs");
    let view = ui.frame(vec![]);
    text(&view, "#13 has no prefab source");
    assert!(visible_text(&view, "Revert Field").is_none());
    open_positions(&mut ui);
    text(&ui.frame(vec![]), "Matches sources");
    ui.app.state.select(Some(id(13)));
    ui.frame(vec![]);
    ui.app.state.select_many(vec![id(23), id(24)]);
    let view = ui.frame(vec![]);
    assert!(visible_text(&view, "Matches sources").is_none());
    assert!(!ui.app.state.can_undo());
}

#[test]
#[ignore = "实际 GPU 与只读 XGame，需要 XGC_SAVE_PROJECT、XGC_WINDOWS_OUTPUT"]
fn mixed_prefab_source_rows_at_three_widths() {
    use super::super::{
        egui,
        gpu::{frames_at, pointer, press},
        EditorApp,
    };
    use std::{path::PathBuf, time::Instant};
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let shot = |tag: &str| out.join(format!("prefab-{tag}-{w}.png"));
        let mut app = EditorApp::new(EditorState::load(&root, false).unwrap(), Default::default());
        let original = app.state.world().world_data();
        let mut frame = frames_at(w, h, Instant::now);
        app.content_open = Some(false);
        press(w, &mut frame, &mut app, "#22", None);
        let pos = text(&frame(&mut app, vec![], None).0, "#24");
        frame(&mut app, vec![egui::Event::PointerMoved(pos)], None);
        for down in [true, false] {
            let mut e = pointer(pos, down);
            if let egui::Event::PointerButton { modifiers, .. } = &mut e {
                modifiers.shift = true;
            }
            frame(&mut app, vec![e], None);
        }
        assert_eq!(app.state.group(), [id(22), id(23), id(24)]);
        press(w, &mut frame, &mut app, "position (m)", None);
        press(w, &mut frame, &mut app, "Compare Prefabs", None);
        frame(&mut app, vec![], None);
        let screen = frame(&mut app, vec![], Some(&shot("review"))).0;
        text(&screen, "Includes root placement");
        text(&screen, "1 of 3 differ");
        assert!(text(&screen, "Revert Field").y < h as f32 - 28.);
        assert!(app.state.world().world_data() == original && !app.state.can_undo());
        press(w, &mut frame, &mut app, "Back", None);
        press(w, &mut frame, &mut app, "position (m)", None);
        press(w, &mut frame, &mut app, "Search common properties", None);
        frame(&mut app, vec![egui::Event::Text("core.name".into())], None);
        press(w, &mut frame, &mut app, "value", None);
        press(w, &mut frame, &mut app, "Use #22", None);
        let before = app.state.world().world_data();
        press(w, &mut frame, &mut app, "Compare Prefabs", None);
        frame(&mut app, vec![], None);
        let screen = frame(&mut app, vec![], Some(&shot("names"))).0;
        text(&screen, "2 of 3 differ");
        for label in ["Middle", "Top"] {
            text(&screen, label);
        }
        press(w, &mut frame, &mut app, "Revert Field", None);
        assert_eq!(app.state.group(), [id(22), id(23), id(24)]);
        for (n, label) in [(22, "Pillar"), (23, "Middle"), (24, "Top")] {
            assert_eq!(
                app.state.world().get_field(
                    id(n),
                    <xgc_world::Name as xgc_world::Component>::ID,
                    "value"
                ),
                Some(xgc_world::Value::String(label.into()))
            );
        }
        frame(&mut app, vec![], Some(&shot("restored")));
        press(w, &mut frame, &mut app, "Undo", None);
        assert!(app.state.world().world_data() == before);
        press(w, &mut frame, &mut app, "Undo", None);
        assert!(app.state.world().world_data() == original && !app.state.is_dirty());
    }
}

#[test]
fn mixed_prefab_same_filename_different_guid_and_changed_variant() {
    use xgc_world::{Component, Name, PrefabFieldOverride, Value};
    let (project, mut ui) = pillar();
    let variants = project.0.join("Prefabs/Variants");
    fs::create_dir(&variants).unwrap();
    let file = variants.join("Pillar.prefab.json");
    let write = |name: &str| {
        xgc_store::save_prefab(
            &file,
            &xgc_store::PrefabDefinition::Variant {
                base: "guid://3444c856a89c3140a1b95ceed99f4989".into(),
                overrides: vec![PrefabFieldOverride {
                    source_id: id(36),
                    component: Name::ID,
                    field_path: "value".into(),
                    value: Value::String(name.into()),
                }],
                structure: vec![],
            },
        )
        .unwrap()
    };
    write("Copper");
    fs::write(
        file.with_extension("json.meta"),
        r#"(guid: "00000000000000000000000000000063", kind: Prefab)"#,
    )
    .unwrap();
    let second = ui.app.state.instantiate_prefab_file(&file, None).unwrap();
    for entity in [id(22), second] {
        ui.app
            .state
            .edit_field(entity, Name::ID.0, "value", Value::String("Custom".into()))
            .unwrap();
    }
    ui.app.state.select_many(vec![id(22), second]);
    let before = ui.app.state.world().world_data();
    click(&mut ui, "Search common properties");
    ui.frame(vec![super::egui::Event::Text("core.name".into())]);
    click(&mut ui, "value");
    click(&mut ui, "Compare Prefabs");
    text(&ui.frame(vec![]), "Copper");
    write("Brass");
    click(&mut ui, "Revert Field");
    assert!(ui.app.state.world().world_data() == before);
    click(&mut ui, "Refresh Sources");
    text(&ui.frame(vec![]), "Brass");
    click(&mut ui, "Revert Field");
    for (entity, label) in [(id(22), "Pillar"), (second, "Brass")] {
        assert_eq!(
            ui.app.state.world().get_field(entity, Name::ID, "value"),
            Some(Value::String(label.into()))
        );
    }
    click(&mut ui, "Undo");
    assert!(ui.app.state.world().world_data() == before);
}
