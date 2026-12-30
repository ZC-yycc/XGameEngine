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
            ("Window", ""),
            ("Scene Changes", "bottom"),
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
                if tag != "closed" {
                    let a = text(&screen, "Conflict   #13   core.name.value");
                    let b = text(&screen, "Local   #14   core.name.value");
                    let c = text(&screen, "Disk   #22   core.name.value");
                    assert!(a.y + 21. <= b.y && b.y + 21. <= c.y, "列表行必须分别可点击");
                    assert!(
                        text(&screen, "Local").y + 17. <= text(&screen, "Disk").y,
                        "三份值要能逐行比较"
                    );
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
