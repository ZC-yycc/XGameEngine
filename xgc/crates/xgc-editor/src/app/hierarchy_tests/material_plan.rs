//! 两个编辑入口共用同一份字段预演，执行前保留来源、选区与世界基准。
use super::{text, unsaved::click, EditorState, EntityId, HierarchyUi};
use crate::app::first_frame_tests::static_project;

#[test]
fn material_plan_from_group_does_not_write_on_review() {
    let tmp = static_project();
    let mut state = EditorState::open(&tmp.0).unwrap();
    state.select_many(vec![EntityId::from_raw(13), EntityId::from_raw(14)]);
    let mut ui = HierarchyUi::with_state(state, 1280);
    let draft = ui.app.state.world().world_data();
    click(&mut ui, "Edit Materials");
    click(&mut ui, "Review Changes");
    let screen = ui.frame(vec![]);
    text(&screen, "Apply to Draft");
    assert_eq!(draft, ui.app.state.world().world_data());
}
use serde_json::{json, Value as Json};
use std::fs;
use xgc_world::{Component, Material};

fn targets() -> Vec<EntityId> {
    vec![EntityId::from_raw(13), EntityId::from_raw(14)]
}

#[test]
fn material_plan_compare_mcp_and_editor_saved_documents() {
    let left = static_project();
    let right = static_project();
    // 建立清单的写事务会留下锁，先还原为全新检出的工程。
    let lock = right.0.join(".xgc-project.lock");
    if lock.exists() {
        fs::remove_file(lock).unwrap();
    }
    let state = EditorState::open(&left.0).unwrap();
    let path = state.path().unwrap().to_owned();
    let other = right.0.join("showcase.json");
    let before = fs::read(&path).unwrap();
    assert_eq!(fs::read(&other).unwrap(), before);
    let mut ui = HierarchyUi::with_state(state, 1280);
    ui.app.state.select_many(targets());
    let draft = ui.app.state.world().world_data();
    click(&mut ui, "Edit Materials");
    click(&mut ui, "Metallic");
    click(&mut ui, "Review Changes");
    text(&ui.frame(vec![]), "Inherit → Override");
    let copied = click(&mut ui, "Copy Commands").platform_output.copied_text;
    let commands: Json = serde_json::from_str(&copied).unwrap();
    assert_eq!(commands["commands"].as_array().unwrap().len(), 2);
    let mut server = xgc_agent::Mcp::new();
    let (mut calls, mut bytes) = (0, 0);
    let mut invoke = |name: &str, arguments: Json| {
        calls += 1;
        let request = json!({"jsonrpc":"2.0","id":calls,"method":"tools/call","params":{"name":name,"arguments":arguments}});
        let line = server.handle_line(&request.to_string()).unwrap();
        bytes += line.len();
        let response: Json = serde_json::from_str(&line).unwrap();
        assert_eq!(response["result"]["isError"], false, "{response}");
        serde_json::from_str::<Json>(response["result"]["content"][0]["text"].as_str().unwrap())
            .unwrap()
    };
    invoke("world_load", json!({"path":other}));
    invoke(
        "world_query",
        json!({"component":"render.material","limit":2}),
    );
    let plan = invoke("edit_plan", commands);
    assert_eq!(plan["base_revision"], draft.revision);
    for (index, id) in targets().into_iter().enumerate() {
        let row = &plan["preview"][index];
        assert_eq!(row["entity"], id.to_string());
        assert_eq!(row["field"], "metallic");
        assert_eq!(row["before"]["value"], 0.);
        assert_eq!(row["after"]["value"], 0.5);
        assert_eq!(row["linked"][0], "metallic_override");
        assert_eq!(row["linked"][1]["value"], false);
        assert_eq!(row["linked"][2]["value"], true);
    }
    assert!(!right.0.join(".xgc-project.lock").exists());
    let params = json!({"plan_id":plan["plan_id"],"base_revision":plan["base_revision"],"idempotency_key":"material-change"});
    let receipt = invoke("edit_apply", params.clone());
    assert_eq!(invoke("edit_apply", params), receipt);
    assert_eq!(receipt["revision"], draft.revision + 1);
    assert_eq!(before, fs::read(&other).unwrap());
    invoke("world_save", json!({"path":other}));
    eprintln!("MCP calls={calls} bytes={bytes} manual=0");
    click(&mut ui, "Apply to Draft");
    assert_eq!(before, fs::read(&path).unwrap());
    let state = &mut ui.app.state;
    for id in targets() {
        let m = state
            .world()
            .get::<Material>(state.world().key(id).unwrap())
            .unwrap();
        assert!(m.metallic_override);
        assert_eq!(m.metallic, 0.5);
    }
    assert!(state.undo().unwrap());
    assert_eq!(state.world().world_data(), draft);
    assert!(!state.undo().unwrap());
    assert!(state.redo().unwrap());
    state.save().unwrap();
    let saved = fs::read(&path).unwrap();
    assert_ne!(before, saved);
    assert_eq!(fs::read(&other).unwrap(), saved);
    for source in [&path, &other] {
        assert_eq!(
            EditorState::open(source).unwrap().world().world_data(),
            state.world().world_data()
        );
    }
}

#[test]
fn material_plan_stale_and_cancel_keep_the_original_draft() {
    let tmp = static_project();
    let mut state = EditorState::open(&tmp.0).unwrap();
    let file = state.path().unwrap().to_owned();
    let bytes = fs::read(&file).unwrap();
    state.select_many(targets());
    let mut ui = HierarchyUi::with_state(state, 1280);
    let draft = ui.app.state.world().world_data();
    click(&mut ui, "Edit Materials");
    click(&mut ui, "Review Changes");
    click(&mut ui, "Close");
    ui.app.state.select(Some(targets()[0]));
    click(&mut ui, "Window");
    click(&mut ui, "Material Editor");
    text(
        &ui.frame(vec![]),
        "Scene or selection changed. Cancel Review and check the targets again.",
    );
    click(&mut ui, "Apply to Draft");
    assert_eq!(ui.app.state.world().world_data(), draft);
    ui.app.state.select_many(targets());
    fs::write(&file, b"external").unwrap();
    click(&mut ui, "Apply to Draft");
    assert_eq!(ui.app.state.world().world_data(), draft);
    assert_eq!(fs::read(&file).unwrap(), b"external");
    fs::write(&file, bytes).unwrap();
    click(&mut ui, "Cancel Review");
    assert!(!ui.app.state.is_dirty());
    click(&mut ui, "Inherit");
    click(&mut ui, "Review Changes");
    click(&mut ui, "Apply to Draft");
    for id in targets() {
        assert_eq!(
            ui.app
                .state
                .world()
                .get_field(id, Material::ID, "roughness_override"),
            Some(xgc_world::Value::Bool(false))
        );
    }
}

#[test]
#[ignore = "需 GPU 与 XGC_WINDOWS_OUTPUT"]
fn material_plan_three_sizes() {
    use super::gpu::{frames_at, press};
    use std::{path::PathBuf, time::Instant};
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let shot = |name: &str| out.join(format!("{name}-{width}.png"));
        let tmp = static_project();
        let mut state = EditorState::open(&tmp.0).unwrap();
        state.select_many(targets());
        let path = state.path().unwrap().to_owned();
        let bytes = fs::read(&path).unwrap();
        let mut app = super::EditorApp::new(state, Default::default());
        let now = Instant::now();
        let mut frame = frames_at(width, height, || now);
        macro_rules! clicks {($($key:expr),*)=>{$(press(width,&mut frame,&mut app,$key,None);)*}}
        clicks!("Window");
        let screen = frame(&mut app, vec![], Some(&shot("menu"))).0;
        text(&screen, "Scene");
        text(&screen, "Reset Layout");
        clicks!("Material Editor", "Metallic");
        press(
            width,
            &mut frame,
            &mut app,
            "Review Changes",
            Some(&shot("input")),
        );
        press(
            width,
            &mut frame,
            &mut app,
            "Dock Right",
            Some(&shot("review")),
        );
        press(
            width,
            &mut frame,
            &mut app,
            "Maximize",
            Some(&shot("right")),
        );
        press(width, &mut frame, &mut app, "Restore", Some(&shot("max")));
        clicks!("Close", "Window", "Material Editor");
        fs::write(&path, b"changed").unwrap();
        clicks!("Apply to Draft");
        assert!(!app.state.is_dirty());
        frame(&mut app, vec![], Some(&shot("conflict")));
        fs::write(&path, &bytes).unwrap();
        clicks!("Apply to Draft");
        assert!(app.state.is_dirty());
        frame(&mut app, vec![], Some(&shot("applied")));
        assert_eq!(bytes, fs::read(&path).unwrap());
    }
}
