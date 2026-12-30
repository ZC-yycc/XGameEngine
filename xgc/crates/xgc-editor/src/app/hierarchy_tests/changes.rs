//! 两个独立编辑会话分别修改同一个临时项目，不依赖外部版本库。
use super::{text, unsaved::click, EditorState, EntityId, HierarchyUi, Name};
use crate::app::first_frame_tests::static_project;
use xgc_reflect::{Component, Value};

fn rename(state: &mut EditorState, n: u64, name: &str) {
    state
        .edit_field(
            EntityId::from_raw(n),
            Name::ID.0,
            "value",
            Value::String(name.into()),
        )
        .unwrap();
}

fn two_drafts() -> (crate::scratch::Scratch, EditorState) {
    let scratch = static_project();
    let mut local = EditorState::open(&scratch.0).unwrap();
    let mut disk = EditorState::open(&scratch.0).unwrap();
    rename(&mut local, 13, "West Deck");
    rename(&mut local, 14, "中层");
    rename(&mut disk, 13, "East Deck");
    rename(&mut disk, 22, "North Pillar");
    disk.save().unwrap();
    (scratch, local)
}

#[test]
fn scene_changes_compares_three_versions_and_keeps_conflicting_draft() {
    let (_scratch, local) = two_drafts();
    let path = local.path().unwrap().to_owned();
    let file = std::fs::read(&path).unwrap();
    let before = local.world().world_data();
    let mut ui = HierarchyUi::with_state(local, 1280);
    click(&mut ui, "Window");
    click(&mut ui, "Scene Changes");
    let screen = ui.frame(vec![]);
    for label in ["1 conflict", "1 local", "1 disk", "West Deck", "East Deck"] {
        text(&screen, label);
    }
    click(&mut ui, "Show Object");
    assert_eq!(ui.app.state.selected(), Some(EntityId::from_raw(13)));
    assert!(ui.app.state.save().is_err());
    assert!(ui.app.state.world().world_data() == before && ui.app.state.is_dirty());
    assert_eq!(std::fs::read(&path).unwrap(), file);
    std::fs::write(&path, b"{broken").unwrap();
    click(&mut ui, "Refresh Diff");
    text(&ui.frame(vec![]), "Could not read the scene on disk.");
    assert_eq!(std::fs::read(&path).unwrap(), b"{broken");
    std::fs::write(&path, &file).unwrap();
    click(&mut ui, "Refresh Diff");
    text(&ui.frame(vec![]), "West Deck");
    assert!(ui.app.state.world().world_data() == before);
    assert!(ui.app.state.undo().unwrap() && ui.app.state.undo().unwrap());
    assert!(!ui.app.state.can_undo());
}

#[test]
fn scene_changes_order_and_derived_pose_do_not_count_as_author_edits() {
    let scratch = static_project();
    let state = EditorState::open(&scratch.0).unwrap();
    let path = state.path().unwrap();
    let mut data = xgc_store::load_world(path).unwrap();
    data.entities.reverse();
    for e in &mut data.entities {
        e.components.reverse();
        for component in &mut e.components {
            component.fields.reverse();
        }
    }
    xgc_store::save_world(path, &data).unwrap();
    let mut ui = HierarchyUi::with_state(state, 1280);
    click(&mut ui, "Window");
    click(&mut ui, "Scene Changes");
    text(&ui.frame(vec![]), "No field changes");
    assert!(!ui.app.state.is_dirty() && !ui.app.state.can_undo());
}

#[test]
#[ignore = "需要 GPU 和 XGC_WINDOWS_OUTPUT，使用独立临时项目"]
fn scene_changes_three_widths_dock_close_reopen() {
    use super::{
        gpu::{frames_at, press},
        EditorApp,
    };
    let dir = std::path::PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let (_scratch, state) = two_drafts();
        let path = state.path().unwrap().to_path_buf();
        let disk = std::fs::read(&path).unwrap();
        let before = state.world().world_data();
        let mut app = EditorApp::new(state, Default::default());
        app.content_open = Some(false);
        let mut frame = frames_at(width, height, std::time::Instant::now);
        for (control, tag) in [
            ("Save", "failed"),
            ("Review Changes", "bottom"),
            ("Dock Right", "side"),
            ("Maximize", "large"),
            ("Restore", ""),
            ("Close", "closed"),
            ("Window", ""),
            ("Scene Changes", "back"),
        ] {
            press(width, &mut frame, &mut app, control, None);
            if !tag.is_empty() {
                frame(&mut app, vec![], None);
                let (screen, _) = frame(
                    &mut app,
                    vec![],
                    Some(&dir.join(format!("{tag}-{width}.png"))),
                );
                if tag == "failed" {
                    text(&screen, "Review Changes");
                } else if tag != "closed" {
                    let a = text(&screen, "Conflict   #13   core.name.value");
                    let b = text(&screen, "Local   #14   core.name.value");
                    let c = text(&screen, "Disk   #22   core.name.value");
                    assert!(a.y + 21. <= b.y && b.y + 21. <= c.y, "列表行必须分别可点击");
                    let local = text(&screen, "Local");
                    let disk = text(&screen, "Disk");
                    if matches!(tag, "bottom" | "large") {
                        assert!(
                            disk.x > local.x + 140. && (local.y - disk.y).abs() < 1.,
                            "宽栏应并排显示草稿和磁盘值"
                        );
                        assert!(
                            (text(&screen, "West Deck").y - text(&screen, "East Deck").y).abs()
                                < 1.
                        );
                    } else {
                        assert!(
                            local.y + 17. <= disk.y || disk.x > local.x + 140.,
                            "三份值不能重叠"
                        );
                    }
                    text(&screen, "West Deck");
                    text(&screen, "East Deck");
                }
            }
        }
        press(width, &mut frame, &mut app, "1 local", None);
        let (screen, _) = frame(
            &mut app,
            vec![],
            Some(&dir.join(format!("local-{width}.png"))),
        );
        text(&screen, "中层");
        press(width, &mut frame, &mut app, "Show Object", None);
        assert_eq!(app.state.selected(), Some(EntityId::from_raw(14)));
        for label in ["All", "Refresh Diff", "Show Field"] {
            press(width, &mut frame, &mut app, label, None);
        }
        frame(&mut app, vec![], None);
        let (screen, _) = frame(
            &mut app,
            vec![],
            Some(&dir.join(format!("field-{width}.png"))),
        );
        text(&screen, "Entity 14");
        text(&screen, "value");
        assert_eq!(app.field_query, "core.name.value");
        for label in ["Lock", "Window", "Scene Changes"] {
            press(width, &mut frame, &mut app, label, None);
        }
        let (screen, _) = frame(
            &mut app,
            vec![],
            Some(&dir.join(format!("return-{width}.png"))),
        );
        text(&screen, "中层");
        press(
            width,
            &mut frame,
            &mut app,
            "Conflict   #13   core.name.value",
            None,
        );
        press(
            width,
            &mut frame,
            &mut app,
            "Show Field",
            Some(&dir.join(format!("locked-{width}.png"))),
        );
        assert_eq!(app.state.selected(), Some(EntityId::from_raw(14)));
        assert_eq!(app.state.inspector_pin(), app.state.selected());
        assert!(app.state.world().world_data() == before);
        assert_eq!(std::fs::read(&path).unwrap(), disk);
    }
}

#[test]
fn scene_changes_rechecks_targets_and_never_moves_a_lock_on_stale_rows() {
    let (tmp, local) = two_drafts();
    let mut ui = HierarchyUi::with_state(local, 1440);
    let other = EntityId::from_raw(22);
    ui.app.state.select(Some(other));
    ui.app.state.toggle_inspector_pin();
    click(&mut ui, "Window");
    click(&mut ui, "Scene Changes");
    let mut latest = EditorState::open(&tmp.0).unwrap();
    rename(&mut latest, 13, "Tower");
    latest.save().unwrap();
    click(&mut ui, "Show Object");
    assert_eq!(ui.app.state.selected(), Some(other));
    text(
        &ui.frame(vec![]),
        "Changes are out of date. Refresh Diff first.",
    );
    click(&mut ui, "Refresh Diff");
    text(&ui.frame(vec![]), "Tower");
    click(&mut ui, "Show Object");
    assert_eq!(ui.app.state.selected(), Some(EntityId::from_raw(13)));
    assert_eq!(ui.app.state.inspector_pin(), Some(other));
    assert!(ui.app.state.is_dirty());
}

#[test]
fn scene_changes_focus_clear_keeps_the_reviewed_object() {
    let (_tmp, local) = two_drafts();
    let mut ui = HierarchyUi::with_state(local, 1280);
    for label in ["Window", "Scene Changes", "Find object or field"] {
        click(&mut ui, label);
    }
    ui.frame(vec![super::egui::Event::Paste("Pillar".into())]);
    text(&ui.frame(vec![]), "North Pillar");
    click(&mut ui, "Clear");
    click(&mut ui, "Show Object");
    assert_eq!(ui.app.state.selected(), Some(EntityId::from_raw(22)));
}

#[test]
fn scene_changes_focus_restoring_layout_keeps_query_and_target() {
    let (_tmp, local) = two_drafts();
    let config = crate::scratch::Scratch::new();
    let layout = config.0.join("layout.json");
    let mut ui = HierarchyUi::with_state(local, 1440);
    ui.app.enable_layouts(layout.clone());
    for label in ["Window", "Scene Changes", "Find object or field"] {
        click(&mut ui, label);
    }
    ui.frame(vec![super::egui::Event::Paste("core.name".into())]);
    for label in [
        "Local   #14   core.name.value",
        "Window",
        "Save Layout",
        "Window",
        "Reset Layout",
        "Window",
        "Restore Layout",
    ] {
        click(&mut ui, label);
    }
    let screen = ui.frame(vec![]);
    text(&screen, "Clear");
    text(&screen, "中层");
    assert!(!std::fs::read_to_string(layout)
        .unwrap()
        .contains("core.name"));
    for label in ["Hide", "Window", "Scene Changes", "Show Object"] {
        click(&mut ui, label);
    }
    assert_eq!(ui.app.state.selected(), Some(EntityId::from_raw(14)));
}

#[test]
fn scene_changes_focus_refresh_tracks_kind_change_and_removed_field() {
    let (tmp, local) = two_drafts();
    let mut ui = HierarchyUi::with_state(local, 1440);
    let mut disk = EditorState::open(&tmp.0).unwrap();
    for label in ["Window", "Scene Changes", "Disk   #22   core.name.value"] {
        click(&mut ui, label);
    }
    rename(&mut ui.app.state, 22, "South");
    click(&mut ui, "Refresh Diff");
    click(&mut ui, "Show Object");
    assert_eq!(ui.app.state.selected(), Some(EntityId::from_raw(22)));
    click(&mut ui, "Local   #14   core.name.value");
    rename(&mut disk, 14, "中层");
    disk.save().unwrap();
    click(&mut ui, "Refresh Diff");
    text(&ui.frame(vec![]), "中层");
    click(&mut ui, "Show Object");
    assert_eq!(ui.app.state.selected(), Some(EntityId::from_raw(14)));
    assert!(ui.app.state.undo().unwrap());
    assert!(ui.app.state.undo().unwrap());
    assert!(ui.app.state.undo().unwrap());
    click(&mut ui, "Refresh Diff");
    click(&mut ui, "Disk   #14   core.name.value");
    assert!(disk.undo().unwrap());
    disk.save().unwrap();
    click(&mut ui, "Refresh Diff");
    let screen = ui.frame(vec![]);
    assert!(super::visible_text(&screen, "Show Object").is_none());
    text(&screen, "Select a change to review.");
    click(&mut ui, "Disk   #22   core.name.value");
    click(&mut ui, "Show Object");
    assert_eq!(ui.app.state.selected(), Some(EntityId::from_raw(22)));
}

#[test]
fn scene_changes_focus_field_inspector_returns_and_respects_pin() {
    let (_tmp, local) = two_drafts();
    let before = local.world().world_data();
    let mut ui = HierarchyUi::with_state(local, 1440);
    for label in [
        "Window",
        "Scene Changes",
        "Dock Right",
        "Local   #14   core.name.value",
        "Show Field",
    ] {
        click(&mut ui, label);
    }
    let screen = ui.frame(vec![]);
    text(&screen, "Entity 14");
    text(&screen, "value");
    assert_eq!(ui.app.field_query, "core.name.value");
    click(&mut ui, "Lock");
    for label in ["Window", "Scene Changes"] {
        click(&mut ui, label);
    }
    text(&ui.frame(vec![]), "中层");
    for label in ["Conflict   #13   core.name.value", "Show Field"] {
        click(&mut ui, label);
    }
    assert_eq!(ui.app.state.inspected(), Some(EntityId::from_raw(14)));
    assert_eq!(ui.app.state.selected(), Some(EntityId::from_raw(14)));
    assert!(ui.app.state.world().world_data() == before);
}

#[test]
fn scene_changes_review_after_save_failure_cancels_leave_and_never_overwrites() {
    for action in ["Save", "Save and Close", "Save and Open"] {
        let (_tmp, local) = two_drafts();
        let path = local.path().unwrap().to_owned();
        let bytes = std::fs::read(&path).unwrap();
        let before = local.world().world_data();
        let mut ui = HierarchyUi::with_state(local, 1280);
        if action == "Save and Close" {
            super::unsaved::request_close(&mut ui);
        } else if action == "Save and Open" {
            let target = ui
                .app
                .state
                .scenes()
                .find(|p| Some(*p) != ui.app.state.current_scene())
                .unwrap()
                .to_owned();
            ui.app.request_scene(target);
        }
        click(&mut ui, action);
        let out = click(&mut ui, "Review Changes");
        assert!(!out.viewport_output.values().any(|v| v
            .commands
            .iter()
            .any(|c| matches!(c, super::egui::ViewportCommand::Close))));
        assert!(ui.app.prompt.is_none() && !ui.app.close_confirmed);
        text(&ui.frame(vec![]), "1 conflict");
        click(&mut ui, "Show Field");
        text(&ui.frame(vec![]), "Entity 13");
        assert_eq!(ui.app.state.path(), Some(path.as_path()));
        assert!(ui.app.state.is_dirty() && ui.app.state.can_undo());
        assert_eq!(ui.app.state.world().world_data(), before);
        assert_eq!(std::fs::read(path).unwrap(), bytes);
    }
}

#[test]
fn scene_changes_compare_values_side_by_side_on_wide_dock() {
    let (_tmp, local) = two_drafts();
    let mut ui = HierarchyUi::with_state(local, 1280);
    for label in ["Window", "Scene Changes"] {
        click(&mut ui, label);
    }
    let screen = ui.frame(vec![]);
    let a = text(&screen, "West Deck");
    let b = text(&screen, "East Deck");
    assert!(
        b.x > a.x + 140. && (a.y - b.y).abs() < 1.,
        "草稿和磁盘值应并排显示，实际为 {a:?}、{b:?}"
    );
    click(&mut ui, "Dock Right");
    let screen = ui.frame(vec![]);
    assert!(text(&screen, "West Deck").y + 17. < text(&screen, "East Deck").y);
}

#[test]
fn scene_changes_long_values_wrap_inside_their_columns_and_recover_on_read_error() {
    let (tmp, mut local) = two_drafts();
    let mut disk = EditorState::open(&tmp.0).unwrap();
    let a = "西侧平台West".repeat(9);
    let b = "EastPlatform".repeat(7);
    rename(&mut local, 13, &a);
    rename(&mut disk, 13, &b);
    disk.save().unwrap();
    let path = local.path().unwrap().to_owned();
    let bytes = std::fs::read(&path).unwrap();
    let mut ui = HierarchyUi::with_state(local, 1280);
    for label in ["Window", "Scene Changes"] {
        click(&mut ui, label);
    }
    let screen = ui.frame(vec![]);
    let bounds = |label: &str| {
        screen
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                super::egui::Shape::Text(t) if t.galley.text() == label && t.pos.y > 450. => {
                    Some(t.galley.rect.translate(t.pos.to_vec2()))
                }
                _ => None,
            })
            .unwrap()
    };
    let (a, b) = (bounds(&a), bounds(&b));
    assert!(
        a.height() > 24. && b.height() > 24. && a.right() < b.left() && b.right() < 1280.,
        "{a:?} {b:?}"
    );
    click(&mut ui, "Disk   #22   core.name.value");
    std::fs::write(&path, b"{broken").unwrap();
    click(&mut ui, "Refresh Diff");
    text(&ui.frame(vec![]), "Could not read the scene on disk.");
    std::fs::write(&path, bytes).unwrap();
    click(&mut ui, "Refresh Diff");
    click(&mut ui, "Show Field");
    assert_eq!(ui.app.state.selected(), Some(EntityId::from_raw(22)));
}
