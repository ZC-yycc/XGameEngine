//! 属性定位、来源预览和还原用实际控件与原生资产走通。
use super::*;
use crate::fixtures::tree_prefab;
use xgc_world::{Name, Transform};

fn contains(output: &egui::FullOutput, label: &str) -> bool {
    output.shapes.iter().any(|item| {
        matches!(&item.shape, Shape::Text(t) if t.galley.text() == label && item.clip_rect.contains(t.pos + t.galley.size() * 0.5))
    })
}

#[test]
fn collapse_search_and_isolate_keep_normal_folds() {
    let mut ui = Inspector::seeded();
    ui.app.state.add_component(ui.entity, Name::NAME).unwrap();
    let before = ui.app.state.world().world_data();
    ui.click_text("Collapse All");
    assert!(!contains(&ui.render(vec![]), "events (1)"));
    ui.app.field_query = "events".into();
    ui.click_text("animation.animator");
    assert!(!contains(&ui.render(vec![]), "events (1)"));
    ui.app.field_query = "clip".into();
    text_position(&ui.render(vec![]), "clip");
    ui.app.field_query.clear();
    assert!(!contains(&ui.render(vec![]), "events (1)"));
    ui.click_text("Expand All");
    let at = text_position(&ui.render(vec![]), "animation.animator");
    for pressed in [true, false] {
        ui.render(pointer_events(at, egui::PointerButton::Secondary, pressed));
    }
    ui.click_text("Expand Only This Component");
    let frame = ui.render(vec![]);
    assert!(contains(&frame, "events (1)"));
    assert!(!contains(&frame, "value"));
    assert_eq!(ui.app.state.world().world_data(), before);
}

#[test]
fn repeating_a_search_reveals_previously_collapsed_matches() {
    let mut ui = Inspector::seeded();
    ui.app.field_query = "events".into();
    ui.click_text("animation.animator");
    assert!(!contains(&ui.render(vec![]), "events (1)"));
    ui.app.field_query.clear();
    assert!(contains(&ui.render(vec![]), "events (1)"));
    ui.app.field_query = "events".into();
    assert!(contains(&ui.render(vec![]), "events (1)"));
}

#[test]
fn dragging_column_boundary_resizes_fields_without_editing_them() {
    let mut ui = Inspector::seeded();
    ui.app.field_query = "blend_elapsed".into();
    let before = ui.app.state.world().world_data();
    let frame = ui.render(vec![]);
    let pos = text_position(&frame, "42.75");
    let left = frame
        .shapes
        .iter()
        .find_map(|s| match &s.shape {
            Shape::Text(t) if t.galley.text() == "42.75" => Some(t.pos.x),
            _ => None,
        })
        .unwrap();
    let start = egui::pos2(left - 8., pos.y);
    let end = start + egui::vec2(25., 0.);
    ui.pointer_button(start, true);
    ui.render(vec![egui::Event::PointerMoved(end)]);
    ui.pointer_button(end, false);
    let after = text_position(&ui.render(vec![]), "42.75");
    assert!(after.x > pos.x + 18., "{pos:?} -> {after:?}");
    assert_eq!(ui.app.state.world().world_data(), before);
    assert!(!ui.app.state.can_undo());
}

#[test]
fn read_only_field_expands_and_copies_its_full_path() {
    let mut ui = Inspector::seeded();
    let before = ui.app.state.world().world_data();
    ui.app.field_query = "blend_from".into();
    ui.click_text("blend_from_looping");
    let frame = ui.render(vec![]);
    text_position(&frame, "Read only");
    text_position(&frame, "animation.animator.blend_from_looping");
    let at = text_position(&frame, "Copy Path");
    ui.pointer_button(at, true);
    let result = ui.render(button_events(at, false));
    assert_eq!(
        result.platform_output.copied_text,
        "animation.animator.blend_from_looping"
    );
    assert_eq!(ui.app.state.world().world_data(), before);
    assert!(!ui.app.state.can_undo());
}

fn instance(path: &std::path::Path) -> Inspector {
    tree_prefab(path, 2.);
    let mut state = EditorState::new(World::new());
    let root = state.instantiate_prefab_file(path, None).unwrap();
    state.set_entity_position(root, [7., 0., 0.]).unwrap();
    let mut ui = Inspector::new(state, root);
    ui.app.field_query = "core.transform".into();
    ui
}

#[test]
fn reverting_local_position_refreshes_the_whole_subtree_in_one_undo() {
    use super::project_parity::{assert_mcp_world, invoke};
    use serde_json::json;

    let dir = crate::scratch::Scratch::new();
    let mut ui = instance(&dir.0.join("tree.prefab.json"));
    let state = &mut ui.app.state;
    let child = state
        .entities()
        .iter()
        .find(|row| row.parent == Some(ui.entity))
        .unwrap()
        .id;
    let before = state.world().world_data();
    assert_eq!(state.entity_position(child).unwrap()[0], 8.);
    let mut mcp = xgc_agent::Mcp::new();
    invoke(&mut mcp, "world_restore", json!({"data": before}));
    let plan = invoke(
        &mut mcp,
        "edit_plan_prefab_field_revert",
        json!({"entity": ui.entity, "component": Transform::ID.0, "field": "position"}),
    );
    let changes = plan["preview"].as_array().unwrap();
    // 父级局部、父级世界、子级世界位置必须同时展示，不能只给第一条命令填入目标值。
    assert_eq!(changes.len(), 3);
    for change in changes {
        let x = if change["entity"] == json!(child) {
            3.
        } else {
            2.
        };
        assert_eq!(change["after"], json!(Value::Vec3([x, 0., 0.])));
    }
    invoke(&mut mcp, "edit_apply", json!({"plan_id":plan["plan_id"]}));
    assert!(state
        .revert_prefab_field(ui.entity, Transform::ID.0, "position")
        .unwrap());
    assert_eq!(state.entity_position(child).unwrap()[0], 3.);
    assert_eq!(state.entity_position(ui.entity).unwrap()[0], 2.);
    assert_mcp_world(
        &mut mcp,
        &state.world().world_data(),
        state.world().state_hash(),
    );
    assert!(state.undo().unwrap());
    assert_eq!(state.world().world_data(), before);
}

#[test]
fn preview_is_invalidated_when_the_draft_changes() {
    let dir = crate::scratch::Scratch::new();
    let mut ui = instance(&dir.0.join("tree.prefab.json"));
    ui.click_text("position (m)");
    text_position(&ui.render(vec![]), "Revert Field");
    ui.app
        .state
        .set_entity_position(ui.entity, [2., 0., 0.])
        .unwrap();
    assert!(!contains(&ui.render(vec![]), "Revert Field"));
    ui.click_text("position (m)");
    text_position(&ui.render(vec![]), "Matches source");
}

#[test]
fn stale_prefab_field_preview_cannot_apply_unseen_values() {
    let dir = crate::scratch::Scratch::new();
    let path = dir.0.join("tree.prefab.json");
    let mut ui = instance(&path);
    let before = ui.app.state.world().world_data();
    let history = ui.app.state.undo.len();
    ui.click_text("position (m)");
    let frame = ui.render(vec![]);
    text_position(&frame, "tree.prefab.json");
    text_position(&frame, "[2, 0, 0]");
    let at = text_position(&frame, "Revert Field");
    tree_prefab(&path, 4.);
    ui.click(at);
    assert_eq!(ui.app.state.world().world_data(), before);
    assert_eq!(ui.app.state.undo.len(), history);
    assert!(ui.app.status.as_deref().unwrap().contains("changed"));
    ui.click_text("position (m)");
    text_position(&ui.render(vec![]), "[4, 0, 0]");
    ui.click_text("Revert Field");
    assert_eq!(ui.app.state.entity_position(ui.entity).unwrap()[0], 4.);
    assert!(ui.app.state.undo().unwrap());
    assert_eq!(ui.app.state.world().world_data(), before);
}

#[test]
fn inspector_target_pinned_revert_reads_the_locked_instance_after_selecting_another_object() {
    let dir = crate::scratch::Scratch::new();
    let mut ui = instance(&dir.0.join("tree.prefab.json"));
    let root = ui.entity;
    ui.click_text("Lock");
    let other = ui.app.state.spawn_entity("Ordinary").unwrap();
    ui.app.state.select(Some(other));
    let before = ui.app.state.world().world_data();
    ui.click_text("position (m)");
    ui.click_text("Revert Field");
    assert_eq!(ui.app.state.entity_position(root).unwrap()[0], 2.);
    assert_eq!(ui.app.state.selected(), Some(other));
    assert!(ui.app.state.undo().unwrap());
    assert!(ui.app.state.world().world_data() == before);
}

#[test]
fn property_session_revert_must_reject_an_identical_reopened_instance() {
    let dir = crate::scratch::Scratch::new();
    let path = dir.0.join("same.prefab.json");
    let mut ui = instance(&path);
    ui.click_text("position (m)");
    let details = ui.app.field_details.take().unwrap();
    let mut other = instance(&path);
    let state = &mut other.app.state;
    assert_eq!(
        ui.app.state.world().world_data(),
        state.world().world_data()
    );
    let before = state.world().world_data();
    let steps = state.undo.len();
    assert!(details.apply(state).is_err(), "过期预览覆盖了新实例");
    assert_eq!(state.world().world_data(), before);
    assert_eq!(state.undo.len(), steps);
}

#[test]
fn property_session_revert_must_reject_a_sibling_history_branch() {
    let dir = crate::scratch::Scratch::new();
    let mut ui = instance(&dir.0.join("same.prefab.json"));
    ui.app.state.checkpoint();
    ui.app
        .state
        .set_entity_position(ui.entity, [9., 0., 0.])
        .unwrap();
    ui.click_text("position (m)");
    let details = ui.app.field_details.take().unwrap();
    let state = &mut ui.app.state;
    let rev = state.world().revision();
    assert!(state.undo().unwrap());
    state.set_entity_position(ui.entity, [11., 0., 0.]).unwrap();
    assert_eq!(rev, state.world().revision());
    let before = state.world().world_data();
    assert!(
        details.apply(state).is_err(),
        "相同修订号下采用了未复核的还原"
    );
    assert_eq!(state.world().world_data(), before);
}
