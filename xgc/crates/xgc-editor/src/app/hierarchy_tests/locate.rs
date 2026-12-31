//! 单击和双击用同一字段的原始鼠标事件，检查准确定位、返回和过期引用。
use super::{
    audio::workspace, egui, text, unsaved::click, visible_text, EditorApp, EditorState, EntityId,
    HierarchyUi,
};
use crate::{fixtures::static_project, AssetKind};
use std::{fs, path::PathBuf};

const BEEP: &str = "guid://9b1f53440712e1c691708b1f952e9208";
const SOURCE: &str = "Resources/Beep.wav";
const OTHER: &str = "Library/Beep.wav";

fn pointer(ui: &mut HierarchyUi<'_>, label: &str) -> egui::Pos2 {
    ui.frame(vec![]);
    let pos = text(&ui.frame(vec![]), label);
    ui.frame(vec![egui::Event::PointerMoved(pos)]);
    pos
}
fn double(ui: &mut HierarchyUi<'_>, label: &str) {
    let pos = pointer(ui, label);
    for _ in 0..2 {
        ui.button(pos, true);
        ui.button(pos, false);
    }
    ui.frame(vec![]);
}

#[test]
fn inspector_locate_guid_with_same_name_preserves_context_and_can_return() {
    let (tmp, mut ui) = workspace(BEEP);
    fs::copy(tmp.0.join(SOURCE), tmp.0.join(OTHER)).unwrap();
    ui.app.content_open = Some(false);
    ui.app.selected_asset = Some("Resources/Click.wav".into());
    ui.app.asset_query = "Click".into();
    ui.app.browser.kinds.insert(AssetKind::Audio);
    ui.app.precise.path = "keep".into();
    let snapshot = ui.app.state.world().world_data();
    click(&mut ui, "Lock");
    double(&mut ui, "Beep.wav");
    assert_eq!(ui.app.selected_asset.as_deref(), Some(SOURCE));
    assert!(ui.app.prompt.is_none());
    text(&ui.frame(vec![]), SOURCE);
    let copy = click(&mut ui, "Copy Path");
    assert_eq!(copy.platform_output.copied_text, SOURCE);
    click(&mut ui, "Back to Assets");
    assert_eq!(ui.app.asset_query, "Click");
    assert_eq!(
        ui.app.browser.kinds.iter().copied().collect::<Vec<_>>(),
        [AssetKind::Audio]
    );
    assert_eq!(ui.app.precise.path, "keep");
    assert_eq!(
        ui.app.selected_asset.as_deref(),
        Some("Resources/Click.wav")
    );
    assert_eq!(ui.app.content_open, Some(false));
    assert_eq!(ui.app.state.inspector_pin(), Some(EntityId::from_raw(16)));
    assert!(snapshot == ui.app.state.world().world_data());
    assert!(!ui.app.state.can_undo());
}

#[test]
fn inspector_locate_alias_rechecks_search_order_and_reports_disappearance() {
    let (tmp, mut ui) = workspace("Beep.wav");
    let file = tmp.0.join(SOURCE);
    let earlier = tmp.0.join(OTHER);
    let pos = pointer(&mut ui, "Beep.wav");
    fs::copy(&file, &earlier).unwrap();
    for _ in 0..2 {
        ui.button(pos, true);
        ui.button(pos, false);
    }
    assert_eq!(ui.app.selected_asset.as_deref(), Some(OTHER));
    click(&mut ui, "Back to Assets");
    let pos = pointer(&mut ui, "Beep.wav");
    ui.button(pos, true);
    ui.button(pos, false);
    fs::remove_file(earlier).unwrap();
    fs::remove_file(file).unwrap();
    ui.button(pos, true);
    ui.button(pos, false);
    assert!(ui.app.source_visit.is_none() && ui.app.selected_asset.is_none());
    assert!(ui
        .app
        .status
        .as_deref()
        .is_some_and(|s| s.contains("unavailable")));
    text(&ui.frame(vec![]), "Broken reference");
    assert!(!ui.app.state.can_undo());
}

#[test]
fn inspector_locate_script_slot_reads_original_path_without_running_code() {
    let (tmp, mut ui) = workspace(BEEP);
    ui.app.field_query = "script.lua".into();
    let path = "Scripts/fx.lua";
    let before = fs::read(tmp.0.join(path)).unwrap();
    double(&mut ui, "fx.lua");
    text(&ui.frame(vec![]), path);
    assert_eq!(ui.app.selected_asset.as_deref(), Some(path));
    assert_eq!(fs::read(tmp.0.join(path)).unwrap(), before);
    assert!(!ui.app.state.is_dirty() && !ui.app.state.can_undo());
}

#[test]
fn inspector_locate_return_to_docked_inspector_and_restore_a_maximized_panel() {
    use super::projects::panels::arrange;
    use crate::app::windows::Tab;
    let (_tmp, mut ui) = workspace(BEEP);
    arrange(&mut ui, "Content Browser", "Right");
    arrange(&mut ui, "Inspector", "Right");
    assert!(ui.app.windows.visible(Tab::Inspector));
    for zoom in [false, true] {
        if zoom {
            click(&mut ui, "Maximize");
            ui.frame(vec![]);
        }
        double(&mut ui, "Beep.wav");
        assert!(ui.app.windows.visible(Tab::Assets));
        text(&ui.frame(vec![]), SOURCE);
        click(&mut ui, "Back to Assets");
        assert!(ui.app.windows.visible(Tab::Inspector));
        assert_eq!(ui.app.windows.maximized(), zoom);
        assert!(!ui.app.state.can_undo());
    }
}

#[test]
fn inspector_locate_two_pointer_releases_in_one_render_frame() {
    let (_tmp, mut ui) = workspace(BEEP);
    let pos = pointer(&mut ui, "Beep.wav");
    let mut events = Vec::new();
    for _ in 0..2 {
        events.push(egui::Event::PointerMoved(pos));
        events.push(super::gpu::pointer(pos, true));
        events.push(super::gpu::pointer(pos, false));
    }
    ui.frame(events);
    for _ in 0..25 {
        ui.frame(vec![]);
    }
    assert_eq!(ui.app.selected_asset.as_deref(), Some(SOURCE));
    assert!(ui.app.prompt.is_none() && !ui.app.state.is_dirty());
}

#[test]
fn inspector_locate_interrupted_click_must_not_open_a_stale_picker() {
    let (_tmp, mut ui) = workspace(BEEP);
    let pos = pointer(&mut ui, "Beep.wav");
    ui.button(pos, true);
    ui.button(pos, false);
    ui.app.state.select(None);
    for _ in 0..27 {
        ui.frame(vec![]);
    }
    assert!(ui.app.prompt.is_none());
    assert!(ui.app.source_visit.is_none() && !ui.app.state.is_dirty());
}

#[test]
fn inspector_locate_single_click_keeps_the_picker_available_after_the_double_click_interval() {
    let (_tmp, mut ui) = workspace(BEEP);
    let pos = pointer(&mut ui, "Beep.wav");
    ui.button(pos, true);
    ui.button(pos, false);
    for _ in 0..27 {
        ui.frame(vec![]);
    }
    text(&ui.frame(vec![]), "Select Audio");
    click(&mut ui, "Cancel");
    assert!(ui.app.source_visit.is_none() && !ui.app.state.is_dirty());
}

#[test]
fn inspector_locate_locked_target_does_not_claim_to_have_revealed_a_different_field() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    click(&mut ui, "#13");
    click(&mut ui, "Lock");
    ui.app.field_query = "position".into();
    ui.app
        .reveal_resource(EntityId::from_raw(14), crate::resource_ops::Binding::Model);
    assert_eq!(ui.app.state.inspected(), Some(EntityId::from_raw(13)));
    assert_eq!(ui.app.state.selected(), Some(EntityId::from_raw(14)));
    assert_eq!(ui.app.field_query, "position");
    assert!(ui.app.reveal_field.is_none());
    assert!(ui.app.status.as_deref().unwrap().contains("Unlock"));
    assert!(!ui.app.state.is_dirty());
}

#[test]
#[ignore = "需要 GPU 和 XGC_SAVE_PROJECT，在三档视口检查实际材质、模型和脚本定位"]
fn inspector_locate_at_three_widths() {
    use super::gpu::{frames_at, pointer, press};
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let mut app = EditorApp::new(EditorState::load(&root, false).unwrap(), Default::default());
        let before = app.state.world().world_data();
        let mut frame = frames_at(width, height, std::time::Instant::now);
        let shot = |tag: &str| out.join(format!("{tag}-{width}.png"));
        app.content_open = Some(false);
        app.asset_query = "does not match".into();
        for (id, filter, label, path, tag) in [
            (
                12,
                "render.material",
                "Concrete.mat",
                "Resources/Materials/Concrete.mat",
                "material",
            ),
            (25, "render.mesh", "Fox.gltf", "Resources/Fox.gltf", "model"),
            (
                16,
                "script.lua",
                "Spinner.lua",
                "Scripts/Spinner.lua",
                "script",
            ),
        ] {
            app.state.select(Some(EntityId::from_raw(id)));
            app.field_query = filter.into();
            frame(&mut app, vec![], None);
            let (screen, _) = frame(&mut app, vec![], Some(&shot(&format!("field-{tag}"))));
            let at = text(&screen, label);
            frame(&mut app, vec![egui::Event::PointerMoved(at)], None);
            for _ in 0..2 {
                for pressed in [true, false] {
                    frame(&mut app, vec![pointer(at, pressed)], None);
                }
            }
            frame(&mut app, vec![], None);
            let (screen, _) = frame(&mut app, vec![], Some(&shot(tag)));
            text(&screen, path);
            assert!(visible_text(&screen, "Apply Model").is_none());
            assert_eq!(app.selected_asset.as_deref(), Some(path));
            press(width, &mut frame, &mut app, "Back to Assets", None);
            assert_eq!(app.content_open, Some(false));
            assert_eq!(app.asset_query, "does not match");
            assert_eq!(app.state.selected(), Some(EntityId::from_raw(id)));
        }
        assert!(!app.state.can_undo() && before == app.state.world().world_data());
    }
}

#[test]
fn resource_session_single_click_expires_when_reopening_the_same_scene() {
    let (tmp, mut ui) = workspace(BEEP);
    let pos = pointer(&mut ui, "Beep.wav");
    ui.button(pos, true);
    ui.button(pos, false);
    assert!(ui.app.pending_pick.is_some());
    let id = ui.app.state.selected().unwrap();
    ui.app.state = EditorState::open(&tmp.0).unwrap();
    ui.app.state.select(Some(id));
    for _ in 0..27 {
        ui.frame(vec![]);
    }
    assert!(ui.app.windows.picker.is_none());
    assert!(ui.app.pending_pick.is_none());
}
