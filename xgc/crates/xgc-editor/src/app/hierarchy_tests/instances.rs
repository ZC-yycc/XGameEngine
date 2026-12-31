//! 用真实 Pillar 核对层级中的来源导航与只读覆盖提示。
use super::{apply::pillar, egui, key, text, unsaved::click, visible_text, EntityId, HierarchyUi};
use std::fs;
use xgc_reflect::{Component, Value};
use xgc_world::Name;

const PATH: &str = "Prefabs/Pillar.prefab.json";

pub(super) fn secondary(at: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    }
}

pub(super) fn menu(ui: &mut HierarchyUi<'_>, label: &str) -> egui::FullOutput {
    ui.frame(vec![]);
    let pos = super::search::left(&ui.frame(vec![]), label).expect("缺少目标层级行");
    ui.frame(vec![egui::Event::PointerMoved(pos)]);
    for pressed in [true, false] {
        ui.frame(vec![secondary(pos, pressed)]);
    }
    ui.frame(vec![])
}

fn close(ui: &mut HierarchyUi<'_>) {
    ui.frame(vec![key(egui::Key::Escape)]);
    ui.frame(vec![]);
}

#[test]
fn instance_filter_keeps_matching_members_and_restores_selection() {
    let (_project, mut ui) = pillar();
    let before = ui.app.state.selected();
    click(&mut ui, "Filter");
    click(&mut ui, "Instances only");
    let view = ui.frame(vec![]);
    text(&view, "3 / 7");
    for id in ["#22", "#23", "#24"] {
        text(&view, id);
    }
    assert!(visible_text(&view, "#13").is_none());
    click(&mut ui, "×");
    assert_eq!(ui.app.state.selected(), before);
    assert!(!ui.app.state.can_undo());
}

#[test]
fn child_menu_selects_real_root_and_never_selects_an_unrelated_row() {
    let (_project, mut ui) = pillar();
    ui.app.state.select(Some(EntityId::from_raw(13)));
    let normal = menu(&mut ui, "#13");
    assert!(visible_text(&normal, "Show Source Asset").is_none());
    close(&mut ui);
    ui.app.object_query = "#24".into();
    text(&menu(&mut ui, "#24"), "Select Instance Root");
    click(&mut ui, "Select Instance Root");
    assert_eq!(ui.app.state.selected(), Some(EntityId::from_raw(22)));
    assert!(ui.app.object_query.is_empty());
    assert!(!ui.app.state.can_undo());
}

#[test]
fn locate_source_by_guid_without_replacing_filters_or_placement() {
    let (project, mut ui) = pillar();
    let root = &project.0;
    fs::create_dir(root.join("Prefabs/dup")).unwrap();
    fs::copy(root.join(PATH), root.join("Prefabs/dup/Pillar.prefab.json")).unwrap();
    ui.app.asset_query = "other".into();
    ui.app.precise.path = "keep".into();
    ui.app.content_open = Some(false);
    let original = ui.app.state.world().world_data();
    let selected = ui.app.state.selected();
    menu(&mut ui, "#24");
    click(&mut ui, "Show Source Asset");
    let view = ui.frame(vec![]);
    text(&view, PATH);
    assert_eq!(ui.app.selected_asset.as_deref(), Some(PATH));
    assert_eq!(ui.app.state.selected(), selected);
    assert_eq!(ui.app.precise.path, "keep");
    let out = click(&mut ui, "Copy Path");
    assert_eq!(out.platform_output.copied_text, PATH);
    click(&mut ui, "Back to Assets");
    assert_eq!(ui.app.content_open, Some(false));
    assert!(ui.app.selected_asset.is_none());
    assert_eq!(ui.app.asset_query, "other");
    assert_eq!(ui.app.state.world().world_data(), original);
    assert!(!ui.app.state.can_undo());
}

#[test]
fn only_projected_changes_mark_the_member_and_folded_root() {
    let (_project, mut ui) = pillar();
    ui.app
        .state
        .set_entity_position(EntityId::from_raw(22), [4., 3., 2.])
        .unwrap();
    let view = menu(&mut ui, "#22");
    text(&view, "Instance root #22");
    assert!(visible_text(&view, "Child overrides").is_none());
    assert!(visible_text(&view, "core.transform.position").is_none());
    close(&mut ui);
    ui.app
        .state
        .edit_field(
            EntityId::from_raw(23),
            Name::ID.0,
            "value",
            Value::String("changed".into()),
        )
        .unwrap();
    let view = menu(&mut ui, "#23");
    text(&view, "core.name.value");
    close(&mut ui);
    let y = text(&ui.frame(vec![]), "#22").y;
    ui.click(egui::pos2(16., y));
    let view = menu(&mut ui, "#22");
    assert!(visible_text(&view, "#23").is_none());
    text(&view, "Child overrides");
    close(&mut ui);
    assert!(ui.app.state.undo().unwrap());
    let view = menu(&mut ui, "#22");
    assert!(visible_text(&view, "Child overrides").is_none());
    assert!(ui.app.state.can_redo());
}

#[test]
fn stale_source_must_not_silently_open_another_file_with_the_same_name() {
    let (project, mut ui) = pillar();
    let root = &project.0;
    fs::create_dir(root.join("Prefabs/dup")).unwrap();
    fs::rename(root.join(PATH), root.join("Prefabs/dup/Pillar.prefab.json")).unwrap();
    ui.app.content_open = Some(false);
    menu(&mut ui, "#24");
    click(&mut ui, "Show Source Asset");
    assert!(ui.app.selected_asset.is_none());
    assert_eq!(ui.app.content_open, Some(false));
    assert!(ui
        .app
        .status
        .as_deref()
        .unwrap_or_default()
        .to_lowercase()
        .contains("source"));
    let view = menu(&mut ui, "#24");
    text(&view, "Source unavailable");
    assert!(!ui.app.state.can_undo());
}

#[test]
fn escape_returns_from_source_before_clearing_the_object_query() {
    let (_project, mut ui) = pillar();
    ui.app.object_query = "Top".into();
    ui.app.content_open = Some(false);
    ui.app.state.select(Some(EntityId::from_raw(24)));
    menu(&mut ui, "#24");
    click(&mut ui, "Show Source Asset");
    ui.frame(vec![]);
    close(&mut ui);
    assert_eq!(ui.app.content_open, Some(false));
    assert_eq!(ui.app.object_query, "Top");
    assert_eq!(ui.app.state.selected(), Some(EntityId::from_raw(24)));
    assert!(!ui.app.state.can_undo());
}

#[test]
#[ignore = "只读打开 XGC_COMPONENT_PROJECT 的实例，串行使用 GPU"]
fn instance_source_at_three_widths() {
    use super::{gpu, EditorApp, EditorState};
    let root = std::path::PathBuf::from(std::env::var_os("XGC_COMPONENT_PROJECT").unwrap());
    let dir = std::env::temp_dir().join("xgc-instance-source");
    fs::create_dir_all(&dir).unwrap();
    for width in [1280, 1440, 1920] {
        let mut state = EditorState::load(&root, false).unwrap();
        let original = state.world().world_data();
        state.select(Some(EntityId::from_raw(21)));
        let mut app = EditorApp::new(state, Default::default());
        let mut frame = gpu::frames(width);
        let shot = |s: &str| dir.join(format!("{s}-{width}.png"));
        gpu::press(width, &mut frame, &mut app, "Filter", None);
        gpu::press(
            width,
            &mut frame,
            &mut app,
            "Instances only",
            Some(&shot("filter")),
        );
        frame(&mut app, vec![], None);
        let (clean, canvas) = frame(&mut app, vec![], Some(&shot("filtered")));
        text(&clean, "3 / 24");
        assert!(visible_text(&clean, "#21").is_none());
        for label in ["#22", "#23", "#24"] {
            text(&clean, label);
        }
        assert!(app.state.selected().is_none());
        let id = EntityId::from_raw(24);
        app.state
            .edit_field(id, Name::ID.0, "value", Value::String("柱顶".into()))
            .unwrap();
        let (changed, _) = frame(&mut app, vec![], None);
        let pos = text(&changed, "#24");
        for _ in 0..8 {
            let (current, area) = frame(&mut app, vec![], None);
            assert_eq!(area, canvas);
            for label in ["#22", "#23", "#24", "3 / 24"] {
                assert_eq!(text(&clean, label), text(&current, label));
            }
        }
        frame(&mut app, vec![egui::Event::PointerMoved(pos)], None);
        for pressed in [true, false] {
            frame(&mut app, vec![secondary(pos, pressed)], None);
        }
        let (menu, _) = frame(&mut app, vec![], None);
        text(&menu, "core.name.value");
        text(&menu, "Instance root #22");
        gpu::press(
            width,
            &mut frame,
            &mut app,
            "Show Source Asset",
            Some(&shot("changes")),
        );
        frame(&mut app, vec![], None);
        let (source, _) = frame(&mut app, vec![], Some(&shot("source")));
        text(&source, PATH);
        assert_eq!(app.selected_asset.as_deref(), Some(PATH));
        assert!(!app.precise_open());
        gpu::press(width, &mut frame, &mut app, "Back to Assets", None);
        assert!(app.content_open.is_none());
        assert!(app.selected_asset.is_none());
        assert!(app.state.undo().unwrap());
        gpu::press(width, &mut frame, &mut app, "×", None);
        assert_eq!(app.state.selected(), Some(EntityId::from_raw(21)));
        assert_eq!(app.state.world().world_data(), original);
        assert!(!app.state.can_undo() && !app.state.is_dirty());
    }
}

#[test]
fn component_queries_cannot_move_the_viewport() {
    let (_project, mut ui) = pillar();
    let left = |view: &egui::FullOutput| text(view, "Perspective").x;
    let before = left(&ui.frame(vec![]));
    for term in ["t:prefab.instance", "t:animation.animator t:core.name", ""] {
        ui.app.object_query = term.into();
        for _ in 0..8 {
            assert_eq!(
                left(&ui.frame(vec![])),
                before,
                "层级查询改变视口位置 {term}"
            );
        }
    }
}

#[test]
fn writing_back_invalidates_source_without_marking_other_instances_early() {
    let (_project, mut ui) = pillar();
    let other = ui
        .app
        .state
        .instantiate_prefab_file(std::path::Path::new(PATH), Some([3., 2., 1.]))
        .unwrap();
    let other_label = format!("#{other}");
    ui.app.state.select(Some(EntityId::from_raw(22)));
    ui.app
        .state
        .edit_field(
            EntityId::from_raw(23),
            Name::ID.0,
            "value",
            Value::String("changed".into()),
        )
        .unwrap();
    text(&menu(&mut ui, "#22"), "Child overrides");
    close(&mut ui);
    let view = menu(&mut ui, &other_label);
    text(&view, &format!("Instance root #{other}"));
    assert!(visible_text(&view, "Child overrides").is_none());
    close(&mut ui);
    click(&mut ui, "Apply");
    click(&mut ui, "Apply Changes");
    let view = menu(&mut ui, "#22");
    assert!(visible_text(&view, "Child overrides").is_none());
    close(&mut ui);
    text(&menu(&mut ui, &other_label), "Child overrides");
}

#[test]
fn explicit_refresh_rechecks_source_and_keeps_the_draft_untouched() {
    let (project, mut ui) = pillar();
    let asset = project.0.join(PATH);
    let original = fs::read(&asset).unwrap();
    let before = ui.app.state.world().world_data();
    fs::write(&asset, b"not a prefab").unwrap();
    ui.app.refresh_assets();
    text(&menu(&mut ui, "#24"), "Source unavailable");
    close(&mut ui);
    fs::write(&asset, original).unwrap();
    ui.app.refresh_assets();
    let view = menu(&mut ui, "#24");
    text(&view, PATH);
    assert!(visible_text(&view, "Source unavailable").is_none());
    assert_eq!(ui.app.state.world().world_data(), before);
    assert!(!ui.app.state.can_undo());
}

#[test]
fn missing_source_closes_a_previous_preview_of_the_same_asset() {
    let (project, mut ui) = pillar();
    ui.app.content_open = Some(false);
    menu(&mut ui, "#24");
    click(&mut ui, "Show Source Asset");
    assert_eq!(ui.app.selected_asset.as_deref(), Some(PATH));
    fs::rename(project.0.join(PATH), project.0.join("removed.json")).unwrap();
    menu(&mut ui, "#24");
    click(&mut ui, "Show Source Asset");
    assert!(ui.app.selected_asset.is_none());
    assert!(ui.app.source_visit.is_none());
    assert_eq!(ui.app.content_open, Some(false));
    assert!(!ui.app.state.can_undo());
}

#[test]
fn typed_member_edit_updates_the_member_and_root_summary() {
    let (_project, mut ui) = pillar();
    let world = ui.app.state.world_mut().unwrap();
    let key = world.key(EntityId::from_raw(24)).unwrap();
    world.get_mut::<Name>(key).unwrap().value = "renamed".into();
    text(&menu(&mut ui, "#24"), "core.name.value");
    close(&mut ui);
    text(&menu(&mut ui, "#22"), "Child overrides");
}

#[test]
fn only_instances_excludes_a_plugin_with_a_similar_component_name() {
    use xgc_reflect::{ComponentId, F32Component};
    use xgc_world::{ComponentData, World};
    let (_project, fixture) = pillar();
    let mut data = fixture.app.state.world().world_data();
    let mut registry = xgc_world::builtin_registry();
    let plugin = ComponentId(0x8f00_0121);
    registry
        .register_f32(F32Component {
            id: plugin,
            name: "fixture.prefab.instance_hint".into(),
            summary: "同名片段测试".into(),
            fields: vec![],
        })
        .unwrap();
    data.entities
        .iter_mut()
        .find(|e| e.id.raw() == 13)
        .unwrap()
        .components
        .push(ComponentData {
            component: plugin,
            fields: vec![],
        });
    let mut world = World::with_project_registry(&registry).unwrap();
    world.restore_world_data(&data).unwrap();
    let mut ui = HierarchyUi::new(world, 1280);
    ui.app.state.registry = registry;
    ui.frame(vec![]);
    click(&mut ui, "Filter");
    click(&mut ui, "Instances only");
    let view = ui.frame(vec![]);
    assert!(
        super::search::left(&view, "#13").is_none(),
        "误选了只挂插件的普通对象"
    );
    text(&view, "3 / 7");
    ui.app.object_query = "t:instance".into();
    text(&ui.frame(vec![]), "4 / 7");
}

#[test]
fn prefab_session_reopen_drops_cached_source_even_for_same_path() {
    let (project, mut ui) = pillar();
    text(&menu(&mut ui, "#24"), PATH);
    close(&mut ui);
    fs::write(project.0.join(PATH), b"broken after close").unwrap();
    ui.app.state = crate::EditorState::open(&project.0).unwrap();
    let screen = menu(&mut ui, "#24");
    assert!(
        visible_text(&screen, PATH).is_none(),
        "重开工程后复用了旧来源卡片"
    );
    text(&screen, "Source unavailable");
    assert!(!ui.app.state.can_undo());
}
