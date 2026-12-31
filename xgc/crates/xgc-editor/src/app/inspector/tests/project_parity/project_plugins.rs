//! 用同一份声明驱动 Inspector 和 MCP。编辑不应依赖 DLL 能否装载。

use super::{
    assert_mcp_world, click_toolbar, invoke, text_position, Inspector, INSTANCE_ID, MANIFEST,
    PROJECT_NEXT_ID, SCENE,
};
use crate::{
    fixtures::plugins::{
        plugin_sources, prepend_other, write_project, AN_INVALID_LIBRARY, LIBRARY, METADATA,
        SCHEMA, SPINNER,
    },
    scratch::Scratch,
    EditorState,
};
use eframe::egui;
use serde_json::{json, Value as Json};
use std::{fs, path::PathBuf};
use xgc_agent::Mcp;
use xgc_base::EntityId;
use xgc_reflect::{ComponentId, Value};
use xgc_store::{load_world, save_project, save_world, ProjectSession};
use xgc_world::{ComponentData, EntityData};

#[test]
fn plugin_field_documentation_and_source_keep_the_search_and_draft() {
    let dir = Scratch::new();
    let root = dir.0.join("field");
    write_project(&root);
    let original = fs::read(root.join(SCENE)).unwrap();
    let files = plugin_sources(&root);
    let mut ui = Inspector::new(EditorState::open(&root).unwrap(), INSTANCE_ID);
    let before = ui.app.state.world().world_data();
    for term in ["反向", "°/s", "BEHAVIORS-DEMO", "匀速旋转", "speed"] {
        ui.app.field_query = term.into();
        let screen = ui.render(vec![]);
        text_position(&screen, "speed (°/s)");
        text_position(&screen, "behaviors-demo");
    }
    ui.click_text("speed (°/s)");
    text_position(&ui.render(vec![]), "绕 Y 轴的角速度，负值反向");
    ui.click_text("behaviors-demo");
    let screen = ui.render(vec![]);
    for label in [
        "Plugin Details",
        METADATA,
        LIBRARY,
        "Startup trust missing",
        "Plugin files match",
        "behaviors.spinner",
        "behaviors.bobber",
        "绕 Y 轴的角速度，负值反向",
        "Default 75 °/s",
        "Range -720 to 720",
        "Step 5",
    ] {
        text_position(&screen, label);
    }
    ui.click_text("behaviors.bobber");
    let screen = ui.render(vec![]);
    for label in [
        "浮动幅度",
        "Default 0.6 m",
        "Step 0.05",
        "浮动频率",
        "Default 0.5 Hz",
        "Unused in this scene",
    ] {
        text_position(&screen, label);
    }
    ui.click_text("Back to Inspector");
    assert_eq!(ui.app.field_query, "speed");
    text_position(&ui.render(vec![]), "behaviors.spinner.speed");
    assert_eq!(ui.app.state.world().world_data(), before);
    assert!(!ui.app.state.is_dirty() && !ui.app.state.can_undo());
    assert_eq!(plugin_sources(&root), files);
    assert_eq!(fs::read(root.join(SCENE)).unwrap(), original);
}

#[test]
fn plugin_reason_and_long_paths_are_readable_and_copy_exactly() {
    let dir = Scratch::new();
    let root = dir.0.join("paths");
    write_project(&root);
    let manifest = root.join(MANIFEST);
    let mut project = xgc_store::load_project(&manifest).unwrap();
    let paths = [
        format!("{}-a.json", "非常长的插件名称".repeat(5)),
        format!("{}-b.dll", "非常长的插件名称".repeat(5)),
    ];
    let declaration = &mut project.native_plugins[0];
    declaration.metadata = paths[0].clone();
    declaration.library = paths[1].clone();
    fs::write(root.join(&paths[0]), SCHEMA).unwrap();
    fs::write(root.join(&paths[1]), AN_INVALID_LIBRARY).unwrap();
    save_project(&manifest, &project).unwrap();
    let mut ui = Inspector::new(EditorState::open(&root).unwrap(), INSTANCE_ID);
    ui.app.field_query = "-b.dll".into();
    ui.click_text("Plugin Details");
    let screen = ui.render(vec![]);
    let buttons: Vec<_> = screen
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text() == "Copy" => {
                Some(t.pos + t.galley.size() * 0.5)
            }
            _ => None,
        })
        .collect();
    assert_eq!(buttons.len(), 2);
    for (at, expected) in buttons.into_iter().zip(paths) {
        assert!(at.x < 380.);
        ui.pointer_button(at, true);
        let result = ui.render(super::button_events(at, false));
        assert_eq!(result.platform_output.copied_text, expected);
    }
    let raw = ui
        .app
        .play_trust
        .check(&project.native_plugins)
        .unwrap_err();
    assert!(!screen.shapes.iter().any(|s| matches!(&s.shape,
        egui::Shape::Text(t) if t.galley.text().contains("格式错误"))));
    ui.click_text("Show Details");
    let screen = ui.render(vec![]);
    text_position(&screen, "Missing startup grant");
    assert!(!screen
        .shapes
        .iter()
        .any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text()==raw)));
    let at = text_position(&screen, "Copy Reason");
    ui.pointer_button(at, true);
    assert_eq!(
        ui.render(super::button_events(at, false))
            .platform_output
            .copied_text,
        raw
    );
    assert!(!ui.app.state.can_undo() && !ui.app.state.is_dirty());
}

#[test]
fn bobber_keyboard_edit_follows_decimal_step_and_round_trips() {
    let dir = Scratch::new();
    let root = dir.0.join("number");
    write_project(&root);
    let mut ui = Inspector::new(EditorState::open(&root).unwrap(), INSTANCE_ID);
    ui.app
        .state
        .add_component(INSTANCE_ID, "behaviors.bobber")
        .unwrap();
    ui.app.field_query = "amplitude".into();
    let before = ui.app.state.world().world_data();
    ui.click_text("0.60");
    ui.render(vec![egui::Event::Key {
        key: egui::Key::ArrowUp,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }]);
    let field = ui
        .app
        .state
        .world()
        .get_field(INSTANCE_ID, ComponentId(0x8000_0002), "amplitude")
        .unwrap();
    assert_eq!(field.as_f32(), Some(0.65));
    ui.click_text("amplitude (m)");
    let screen = ui.render(vec![]);
    text_position(&screen, "0.65");
    assert!(!screen.shapes.iter().any(|s| matches!(&s.shape,
        egui::Shape::Text(t) if t.galley.text().starts_with("0.64999"))));
    ui.click_text("Plugin Details");
    text_position(&ui.render(vec![]), "Default 0.6 m");
    ui.click_text("Back to Inspector");
    assert!(ui.app.state.undo().unwrap());
    assert_eq!(ui.app.state.world().world_data(), before);
}

#[test]
fn bobber_hover_uses_declared_step_precision() {
    let dir = Scratch::new();
    let root = dir.0.join("hover");
    write_project(&root);
    let mut ui = Inspector::new(EditorState::open(&root).unwrap(), INSTANCE_ID);
    ui.app
        .state
        .add_component(INSTANCE_ID, "behaviors.bobber")
        .unwrap();
    ui.app.field_query = "amplitude".into();
    let at = text_position(&ui.render(vec![]), "amplitude (m)");
    ui.ctx.style_mut(|s| s.interaction.tooltip_delay = 0.);
    ui.render(vec![egui::Event::PointerMoved(at)]);
    for _ in 0..15 {
        ui.render(vec![]);
    }
    let screen = ui.render(vec![]);
    let notes: Vec<_> = screen
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            egui::Shape::Text(t) if t.galley.text().contains("浮动幅度") => {
                Some(t.galley.text())
            }
            _ => None,
        })
        .collect();
    assert!(
        notes
            .iter()
            .any(|s| s.contains("Step 0.05") && !s.contains("0.05000")),
        "{notes:?}"
    );
}

#[test]
fn plugin_source_uses_owning_declaration_and_refresh_checks_the_whole_project() {
    let dir = Scratch::new();
    let root = dir.0.join("owners");
    write_project(&root);
    prepend_other(&root);
    let mut ui = Inspector::new(EditorState::open(&root).unwrap(), INSTANCE_ID);
    ui.click_text("Plugin Details");
    let screen = ui.render(vec![]);
    text_position(&screen, METADATA);
    text_position(&screen, LIBRARY);
    assert!(!screen.shapes.iter().any(|s| matches!(&s.shape,
        egui::Shape::Text(t) if matches!(t.galley.text(), "one.json" | "z-first" | "behaviors.spin"))));
    // 后续帧保持上次核对结果，主动复核才能对磁盘做新的判断。
    fs::write(root.join("one.dll"), b"changed").unwrap();
    text_position(&ui.render(vec![]), "Plugin files match");
    ui.click_text("Verify Again");
    let failed = ui.render(vec![]);
    text_position(&failed, "Plugin verification failed");
    assert!(failed.shapes.iter().any(|s| matches!(&s.shape,
        egui::Shape::Text(t) if t.galley.text().contains("one.dll"))));
    fs::write(root.join("one.dll"), b"other").unwrap();
    ui.click_text("Verify Again");
    text_position(&ui.render(vec![]), "Plugin files match");
    ui.app.state.select(None);
    text_position(&ui.render(vec![]), "Select an object to inspect");
    ui.app.state.select(Some(INSTANCE_ID));
    text_position(&ui.render(vec![]), "speed (°/s)");
    assert!(!ui.app.state.is_dirty());
}

#[test]
fn registered_plugin_inspector_and_mcp_save_identical_scene_bytes_without_a_dll() {
    let dirs = Scratch::new();
    let editor = dirs.0.join("editor");
    let agent = dirs.0.join("agent");
    for root in [&editor, &agent] {
        write_project(root);
    }
    let editor_scene = editor.join(SCENE);
    let agent_scene = agent.join(SCENE);
    let original = fs::read(&editor_scene).unwrap();
    let files = plugin_sources(&editor);
    let mut ui = Inspector::new(EditorState::open(&editor).unwrap(), INSTANCE_ID);
    let mut mcp = Mcp::new();
    let loaded = invoke(&mut mcp, "world_load", json!({"path": agent_scene}));
    assert_eq!(loaded["next_entity_id"], PROJECT_NEXT_ID.to_string());
    let descriptor = invoke(&mut mcp, "engine_describe", Json::Null);
    let session = ProjectSession::open(&editor).unwrap();
    let expected = json!(session.project_components().registry().schema()).to_string();
    let expected: Json = serde_json::from_str(&expected).unwrap();
    assert!(
        descriptor["components"] == expected,
        "Inspector 和 MCP 的完整组件目录必须按同一 JSON 边界比较"
    );
    let types = descriptor["components"]["types"].as_array().unwrap();
    assert_eq!(
        types.len(),
        xgc_world::builtin_registry().schema().types.len() + 2
    );
    for name in ["behaviors.spinner", "behaviors.bobber"] {
        assert!(
            types.iter().any(|entry| entry["name"] == name),
            "缺少 {name}"
        );
    }
    let before = ui.app.state.world().world_data();
    assert_mcp_world(&mut mcp, &before, ui.app.state.world().state_hash());

    drag_speed(&mut ui, "75", 220.0);
    let speed = speed(&ui);
    assert_eq!(speed, Value::F64(720.0));
    let plan = invoke(
        &mut mcp,
        "edit_plan",
        json!({"commands": [{"SetField": {
            "entity": INSTANCE_ID, "component": SPINNER.0, "field": "speed", "value": speed,
        }}]}),
    );
    assert_eq!(plan["valid"], true, "{plan}");
    let receipt = invoke(
        &mut mcp,
        "edit_apply",
        json!({"plan_id": plan["plan_id"], "base_revision": before.revision}),
    );
    assert_eq!(receipt["revision"], before.revision + 1);
    let updated = ui.app.state.world().world_data();
    let updated_hash = ui.app.state.world().state_hash();
    assert_eq!(updated.revision, before.revision + 1);
    assert_mcp_world(&mut mcp, &updated, updated_hash);
    for scene in [&editor_scene, &agent_scene] {
        assert_eq!(fs::read(scene).unwrap(), original);
    }

    click_toolbar(&mut ui, "Play");
    assert!(ui.app.status.as_ref().unwrap().contains("native_plugins"));
    assert!(!ui.app.state.is_playing());
    assert_eq!(ui.app.state.world().world_data(), updated);
    click_toolbar(&mut ui, "Undo");
    assert_eq!(ui.app.state.world().world_data(), before);
    click_toolbar(&mut ui, "Redo");
    assert_eq!(ui.app.state.world().world_data(), updated);
    click_toolbar(&mut ui, "Save");
    assert!(!ui.app.state.is_dirty());
    invoke(&mut mcp, "world_save", json!({"path": agent_scene}));
    let saved = fs::read(&editor_scene).unwrap();
    assert_ne!(saved, original);
    assert_eq!(saved, fs::read(&agent_scene).unwrap());
    assert_eq!(load_world(&editor_scene).unwrap(), updated);
    assert_eq!(
        EditorState::open(&editor_scene)
            .unwrap()
            .world()
            .state_hash(),
        updated_hash
    );
    for root in [&editor, &agent] {
        assert_eq!(plugin_sources(root), files);
    }
}

#[test]
#[ignore = "使用原生 XGame 项目副本及真实 DLL，输出编辑证据和三档 GPU 面板"]
fn actual_xgame_plugin_inspector_evidence() {
    let root = PathBuf::from(std::env::var_os("XGC_EDITOR_PLUGIN_EVIDENCE").unwrap());
    let scene = root.join("editor/scenes/components.json");
    let spinner = EntityId::from_raw(8);
    let mut ui = Inspector::new(EditorState::open(&scene).unwrap(), spinner);
    let baseline = ui.app.state.world().world_data();
    let before_hash = ui.app.state.world().state_hash();
    let no_touch = fs::read(&scene).unwrap();
    assert_eq!(speed(&ui), Value::F64(75.0));
    drag_speed(&mut ui, "75", 12.0);
    let changed_speed = speed(&ui);
    assert_ne!(changed_speed, Value::F64(75.0));
    let changed = ui.app.state.world().world_data();
    let changed_hash = ui.app.state.world().state_hash();
    assert_ne!(changed_hash, before_hash);
    assert_eq!(changed.revision, baseline.revision + 1);
    assert_eq!(fs::read(&scene).unwrap(), no_touch);
    click_toolbar(&mut ui, "Play");
    assert!(ui.app.status.as_ref().unwrap().contains("native_plugins"));
    assert!(!ui.app.state.is_playing());
    click_toolbar(&mut ui, "Undo");
    assert_eq!(ui.app.state.world().world_data(), baseline);
    click_toolbar(&mut ui, "Redo");
    assert_eq!(ui.app.state.world().world_data(), changed);
    click_toolbar(&mut ui, "Save");
    assert!(!ui.app.state.is_dirty());
    assert_eq!(load_world(&scene).unwrap(), changed);
    fs::write(
        root.join("editor.json"),
        serde_json::to_vec_pretty(&json!({
            "before": format!("{before_hash:016x}"), "after": format!("{changed_hash:016x}"),
            "data": changed, "speed": changed_speed,
        }))
        .unwrap(),
    )
    .unwrap();
    crate::app::hierarchy_tests::plugin_panel_screenshots(&scene, &root, spinner);
}

fn drag_speed(ui: &mut Inspector, value: &str, dx: f32) {
    let output = ui.render(Vec::new());
    text_position(&output, "behaviors.spinner");
    text_position(&output, "speed (°/s)");
    let start = text_position(&output, value);
    let end = start + egui::vec2(dx, 0.0);
    ui.pointer_button(start, true);
    ui.render(vec![egui::Event::PointerMoved(end)]);
    ui.pointer_button(end, false);
}

fn speed(ui: &Inspector) -> Value {
    ui.app
        .state
        .world()
        .get_field(ui.entity, SPINNER, "speed")
        .unwrap()
}

#[test]
fn review_session_reopen_cannot_reuse_an_earlier_file_check() {
    let dir = Scratch::new();
    let root = dir.0.join("reopen");
    write_project(&root);
    let mut ui = Inspector::new(EditorState::open(&root).unwrap(), INSTANCE_ID);
    ui.click_text("Plugin Details");
    text_position(&ui.render(vec![]), "Plugin files match");
    ui.app.state = EditorState::open(&root).unwrap();
    ui.app.state.select(Some(INSTANCE_ID));
    fs::write(root.join(LIBRARY), b"changed after open").unwrap();
    ui.render(vec![]);
    assert!(
        ui.app.plugin_details.is_none(),
        "重开同一工程后沿用了上次的插件检查"
    );
    ui.click_text("Plugin Details");
    text_position(&ui.render(vec![]), "Plugin verification failed");
    assert!(!ui.app.state.can_undo());
}

#[test]
fn review_session_held_plugin_link_does_not_retarget_a_reopened_object() {
    let dir = Scratch::new();
    let root = dir.0.join("press");
    write_project(&root);
    let mut ui = Inspector::new(EditorState::open(&root).unwrap(), INSTANCE_ID);
    let at = text_position(&ui.render(vec![]), "Plugin Details");
    ui.pointer_button(at, true);
    ui.app.state = EditorState::open(&root).unwrap();
    ui.app.state.select(Some(INSTANCE_ID));
    ui.pointer_button(at, false);
    assert!(
        ui.app.plugin_details.is_none(),
        "旧松键打开了重开对象的插件详情"
    );
    assert!(!ui.app.state.can_undo());
}

#[test]
fn review_session_locating_another_instance_preserves_locked_property_search() {
    let dir = Scratch::new();
    let root = dir.0.join("locate");
    write_project(&root);
    let other = EntityId::from_raw(12);
    let mut data = load_world(&root.join(SCENE)).unwrap();
    let mut second = EntityData::new(other);
    second.components.push(ComponentData {
        component: ComponentId(0x8000_0002),
        fields: vec![],
    });
    data.entities.push(second);
    save_world(&root.join(SCENE), &data).unwrap();
    let mut ui = Inspector::new(EditorState::open(&root).unwrap(), INSTANCE_ID);
    ui.app.field_query = "speed".into();
    ui.click_text("Lock");
    ui.click_text("Plugin Details");
    ui.click_text("behaviors.bobber");
    ui.click_text("#12");
    assert_eq!(ui.app.state.selected(), Some(other));
    assert_eq!(ui.app.state.inspected(), Some(INSTANCE_ID));
    assert_eq!(
        ui.app.field_query, "speed",
        "定位其他实例覆盖了锁定对象的搜索"
    );
    text_position(&ui.render(vec![]), "speed (°/s)");
    assert!(ui.app.reveal_component.is_none());
    assert!(!ui.app.state.can_undo());
}
