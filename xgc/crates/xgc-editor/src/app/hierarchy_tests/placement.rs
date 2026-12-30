//! 使用完整 XGame 副本投递真实卡片和 Scene 手势，取消不能消耗项目实体号。
use super::{
    egui,
    gpu::{frames_at, pointer, press},
    key, text, EditorApp, EditorState,
};
use crate::{gizmo::project, scratch::Scratch};
use egui::Event::PointerMoved;
use std::{fs, path::PathBuf};
use xgc_world::PrefabInstance;

const CARD: &str = "Pillar.prefab.json";

#[test]
#[ignore = "GPU 和独立项目副本，需要 XGC_SAVE_PROJECT、XGC_WINDOWS_OUTPUT"]
fn placement_from_card_and_drag_in_scene() {
    let source = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let temp = Scratch::new();
        let root = temp.0.join("放置");
        let mut state = EditorState::load(&source, false).unwrap();
        state.save_project_as(&root).unwrap();
        let mut app = EditorApp::new(state, Default::default());
        app.content_open = Some(true);
        app.asset_query = "pillar".into();
        let mut frame = frames_at(width, height, std::time::Instant::now);
        let shot = |tag: &str| out.join(format!("{tag}-{width}.png"));
        let disk = || {
            [
                "project.xgc",
                "scenes/showcase.json",
                "Prefabs/Pillar.prefab.json",
            ]
            .map(|p| fs::read(root.join(p)).unwrap())
        };
        let files = disk();
        let before = app.state.world().world_data();
        let selection = app.state.selected();
        frame(&mut app, vec![], None);
        let (screen, rect) = frame(&mut app, vec![], Some(&shot("start")));
        let card = text(&screen, CARD);
        let view = app.orbit.view(app.viewport.as_ref().unwrap().size);
        let cursor =
            project(view.0, [1.12, 0., 2.86], rect.size().into()).unwrap() + rect.min.to_vec2();
        assert!(rect.contains(cursor), "{cursor:?} {rect:?}");
        frame(&mut app, vec![PointerMoved(card)], None);
        frame(&mut app, vec![pointer(card, true)], None);
        frame(
            &mut app,
            vec![PointerMoved(card - egui::vec2(0., 16.))],
            None,
        );
        frame(&mut app, vec![PointerMoved(cursor)], None);
        frame(&mut app, vec![], Some(&shot("drag")));
        assert_eq!(before, app.state.world().world_data());
        frame(&mut app, vec![pointer(cursor, false)], None);
        assert_eq!(
            app.state.world().len(),
            before.entities.len() + 3,
            "拖入 Scene 应一次放置三个成员 {:?}",
            app.status
        );
        let root_id = app.state.selected().unwrap();
        let world = app.state.world();
        assert!(
            world
                .get::<PrefabInstance>(world.key(root_id).unwrap())
                .unwrap()
                .root
        );
        let pos = app.state.entity_position(root_id).unwrap();
        eprintln!("{width} drop={cursor:?} root={root_id} position={pos:?}");
        assert_eq!([pos[0], pos[2]], [1., 3.]);
        assert!((pos[1] - 0.5).abs() < 0.002, "底面应与地面相接 {pos:?}");
        let placed = world.world_data();
        press(width, &mut frame, &mut app, "Undo", Some(&shot("placed")));
        assert_eq!(app.state.world().world_data().entities, before.entities);
        assert!(!app.state.can_undo());
        press(width, &mut frame, &mut app, "Redo", None);
        assert_eq!(app.state.world().world_data().entities, placed.entities);
        press(width, &mut frame, &mut app, "Save", None);
        let saved = disk();
        assert_eq!(saved[2], files[2]);
        let reopened = EditorState::open(&root).unwrap();
        assert_eq!(reopened.entity_position(root_id), Some(pos));
        assert_eq!(reopened.world().len(), placed.entities.len());
        let baseline = app.state.world().world_data();
        let original = app.state.selected();
        press(width, &mut frame, &mut app, CARD, None);
        press(width, &mut frame, &mut app, "Place", Some(&shot("card")));
        let target = cursor - egui::vec2(110., 25.);
        let (_, canvas) = frame(&mut app, vec![PointerMoved(target)], Some(&shot("hover")));
        assert_eq!(rect, canvas);
        frame(&mut app, vec![key(egui::Key::Escape)], None);
        frame(&mut app, vec![], Some(&shot("cancel")));
        assert_eq!(disk(), saved);
        assert_eq!(app.state.world().world_data(), baseline);
        assert_eq!(app.state.selected(), original);
        assert!(!app.state.is_dirty());
        assert_ne!(Some(root_id), selection);

        let mut first = None;
        for tail in [false, true] {
            press(width, &mut frame, &mut app, "Place", None);
            frame(&mut app, vec![PointerMoved(target)], None);
            frame(&mut app, vec![pointer(target, true)], None);
            let mut up = vec![pointer(target, false)];
            if tail {
                up.push(PointerMoved(cursor));
            }
            frame(&mut app, up, None);
            assert_eq!(app.state.world().len(), placed.entities.len() + 3);
            assert_ne!(app.state.selected(), original);
            let point = app
                .state
                .entity_position(app.state.selected().unwrap())
                .unwrap();
            assert_eq!(
                *first.get_or_insert(point),
                point,
                "松手后移到上个落点不应改变放置位置"
            );
            assert!(app.state.undo().unwrap());
            assert_eq!(app.state.world().world_data().entities, baseline.entities);
        }
    }
}

fn isolated() -> (Scratch, EditorApp<'static>) {
    let source = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let temp = Scratch::new();
    let mut state = EditorState::load(&source, false).unwrap();
    state.save_project_as(temp.0.join("stage")).unwrap();
    let mut app = EditorApp::new(state, Default::default());
    app.content_open = Some(true);
    app.asset_query = "pillar".into();
    (temp, app)
}

#[test]
#[ignore = "GPU 与 XGC_SAVE_PROJECT"]
fn placement_right_drag_never_commits() {
    let (_temp, mut app) = isolated();
    let mut frame = frames_at(1280, 720, std::time::Instant::now);
    frame(&mut app, vec![], None);
    let (screen, view) = frame(&mut app, vec![], None);
    let card = text(&screen, CARD);
    let target = view.center() + egui::vec2(40., 64.);
    let before = app.state.world().len();
    frame(&mut app, vec![PointerMoved(card)], None);
    frame(
        &mut app,
        vec![super::instances::secondary(card, true)],
        None,
    );
    frame(
        &mut app,
        vec![PointerMoved(card - egui::vec2(0., 16.))],
        None,
    );
    frame(&mut app, vec![PointerMoved(target)], None);
    frame(
        &mut app,
        vec![super::instances::secondary(target, false)],
        None,
    );
    assert_eq!(app.state.world().len(), before, "右键拖动不能生成预制体");
    assert!(app.placement.is_none());
}

#[test]
#[ignore = "GPU 与 XGC_SAVE_PROJECT"]
fn placement_cancel_drag_immediately_clears_and_drop_outside_does_nothing() {
    let (temp, mut app) = isolated();
    let read = || fs::read(temp.0.join("stage/project.xgc")).unwrap();
    let disk = read();
    let mut frame = frames_at(1280, 720, std::time::Instant::now);
    frame(&mut app, vec![], None);
    let (screen, view) = frame(&mut app, vec![], None);
    let card = text(&screen, CARD);
    let target = view.center() + egui::vec2(40., 64.);
    let before = app.state.world().world_data();
    for cancel in [false, true] {
        frame(&mut app, vec![PointerMoved(card)], None);
        frame(&mut app, vec![pointer(card, true)], None);
        frame(
            &mut app,
            vec![PointerMoved(card - egui::vec2(0., 16.))],
            None,
        );
        frame(&mut app, vec![PointerMoved(target)], None);
        assert!(app.placement.is_some());
        let end = if cancel {
            frame(&mut app, vec![key(egui::Key::Escape)], None);
            assert!(app.placement.is_none(), "拖动中已按 Esc 却仍显示放置模式");
            target
        } else {
            let other = card + egui::vec2(200., 0.);
            frame(&mut app, vec![PointerMoved(other)], None);
            other
        };
        frame(&mut app, vec![pointer(end, false)], None);
        assert!(app.placement.is_none());
        assert_eq!(before, app.state.world().world_data());
        assert_eq!(read(), disk);
        assert!(!app.state.can_undo());
    }
}

#[test]
#[ignore = "GPU 与 XGC_SAVE_PROJECT"]
fn placement_changed_source_requires_new_preview() {
    let (temp, mut app) = isolated();
    let root = temp.0.join("stage");
    let path = root.join("Prefabs/Pillar.prefab.json");
    let original = fs::read_to_string(&path).unwrap();
    let manifest = fs::read(root.join("project.xgc")).unwrap();
    let mut frame = frames_at(1280, 720, std::time::Instant::now);
    let before = app.state.world().world_data();
    press(1280, &mut frame, &mut app, CARD, None);
    press(1280, &mut frame, &mut app, "Place", None);
    let (_, view) = frame(&mut app, vec![], None);
    let target = view.center() + egui::vec2(40., 64.);
    frame(&mut app, vec![PointerMoved(target)], None);
    assert!(app.placement.is_some());
    let changed = original.replace("Middle", "中段");
    assert_ne!(original, changed);
    fs::write(&path, &changed).unwrap();
    for down in [true, false] {
        frame(&mut app, vec![pointer(target, down)], None);
    }
    assert_eq!(app.state.world().world_data(), before);
    assert_eq!(fs::read(root.join("project.xgc")).unwrap(), manifest);
    assert!(!app.state.can_undo());
    assert_eq!(
        app.status.as_deref(),
        Some("Prefab changed. Start placement again.")
    );
    press(1280, &mut frame, &mut app, "Place", None);
    frame(&mut app, vec![PointerMoved(target)], None);
    for down in [true, false] {
        frame(&mut app, vec![pointer(target, down)], None);
    }
    assert_eq!(app.state.world().len(), before.entities.len() + 3);
    assert_eq!(fs::read_to_string(path).unwrap(), changed);
}

#[test]
#[ignore = "需要 XGC_SAVE_PROJECT 和 GPU，核对工具展开前后的目标落点"]
fn precise_toolbar_preserves_projected_target_with_or_without_browser() {
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    let mut errors = vec![];
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let (_temp, mut app) = isolated();
        app.content_open = Some(width != 1280);
        app.precise.path = "Prefabs/Pillar.prefab.json".into();
        let mut frame = frames_at(width, height, std::time::Instant::now);
        let sample = |app: &EditorApp<'_>, rect: egui::Rect| {
            let matrix = app.orbit.view(app.viewport.as_ref().unwrap().size).0;
            let pos =
                project(matrix, [1.12, 0., 2.86], rect.size().into()).unwrap() + rect.min.to_vec2();
            (rect, pos)
        };
        frame(&mut app, vec![], None);
        let (_, rect) = frame(
            &mut app,
            vec![],
            Some(&out.join(format!("closed-{width}.png"))),
        );
        let first = sample(&app, rect);
        press(width, &mut frame, &mut app, "Prefabs", None);
        frame(&mut app, vec![], None);
        let (_, rect) = frame(
            &mut app,
            vec![],
            Some(&out.join(format!("open-{width}.png"))),
        );
        let next = sample(&app, rect);
        eprintln!("{width} {first:?} -> {next:?}");
        if first != next {
            errors.push(width);
        }
    }
    assert!(errors.is_empty(), "展开精确放置后目标位置改变 {errors:?}");
}

#[test]
#[ignore = "需要 XGC_SAVE_PROJECT 和 GPU，预览后换源不能领号"]
fn precise_card_cannot_place_an_unseen_replacement() {
    let (temp, mut app) = isolated();
    let root = temp.0.join("stage");
    let path = root.join("Prefabs/Pillar.prefab.json");
    let manifest = fs::read(root.join("project.xgc")).unwrap();
    let before = app.state.world().world_data();
    let mut frame = frames_at(1280, 720, std::time::Instant::now);
    press(1280, &mut frame, &mut app, CARD, None);
    press(1280, &mut frame, &mut app, "XYZ", None);
    let bytes = fs::read_to_string(&path).unwrap();
    fs::write(&path, bytes.replace("Middle", "中段")).unwrap();
    press(1280, &mut frame, &mut app, "Place at XYZ", None);
    assert_eq!(app.state.world().world_data(), before);
    assert_eq!(fs::read(root.join("project.xgc")).unwrap(), manifest);
    assert!(!app.state.can_undo());
    text(
        &frame(&mut app, vec![], None).0,
        "Prefab changed. Start placement again.",
    );
    press(1280, &mut frame, &mut app, "Preview", None);
    press(1280, &mut frame, &mut app, "Place at XYZ", None);
    assert_eq!(app.state.world().len(), before.entities.len() + 3);
}

#[test]
#[ignore = "需要 XGC_SAVE_PROJECT 和 GPU，手填路径也要校验原始来源"]
fn precise_manual_source_cannot_be_replaced_before_commit() {
    let (temp, mut app) = isolated();
    let root = temp.0.join("stage");
    let path = root.join("Prefabs/Pillar.prefab.json");
    let manifest = fs::read(root.join("project.xgc")).unwrap();
    let before = app.state.world().world_data();
    let mut frame = frames_at(1280, 720, std::time::Instant::now);
    press(1280, &mut frame, &mut app, CARD, None);
    press(1280, &mut frame, &mut app, "Prefabs", None);
    let bytes = fs::read_to_string(&path).unwrap();
    fs::write(&path, bytes.replace("Middle", "未见过的名称")).unwrap();
    press(1280, &mut frame, &mut app, "Place at XYZ", None);
    assert_eq!(
        app.state.world().len(),
        before.entities.len(),
        "仅凭路径直接放置了换源后的树"
    );
    assert_eq!(fs::read(root.join("project.xgc")).unwrap(), manifest);
    assert!(!app.state.can_undo());
}

#[test]
#[ignore = "GPU 和隔离工程核对三档精确输入与停靠，需要 XGC_SAVE_PROJECT、XGC_WINDOWS_OUTPUT"]
fn precise_coordinates_keep_draft_and_commit_exactly_one_tree() {
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let (temp, mut app) = isolated();
        let root = temp.0.join("stage");
        let original = app.state.world().world_data();
        let disk = || {
            [
                "project.xgc",
                "scenes/showcase.json",
                "Prefabs/Pillar.prefab.json",
                "Prefabs/Pillar.prefab.json.meta",
            ]
            .map(|f| fs::read(root.join(f)).unwrap())
        };
        let before = disk();
        let mut frame = frames_at(width, height, std::time::Instant::now);
        let shot = |tag: &str| out.join(format!("{tag}-{width}.png"));
        if width == 1440 {
            press(width, &mut frame, &mut app, "List", None);
        }
        press(width, &mut frame, &mut app, CARD, None);
        let (_, rect) = frame(&mut app, vec![], Some(&shot("entry")));
        press(width, &mut frame, &mut app, "XYZ", None);
        frame(&mut app, vec![], None);
        let (_, shown) = frame(&mut app, vec![], None);
        assert_eq!(rect, shown);
        edit_coordinate(&mut frame, &mut app, "X", "1.125");
        edit_coordinate(&mut frame, &mut app, "Y", "-0.125");
        edit_coordinate(&mut frame, &mut app, "Z", "NaN");
        press(
            width,
            &mut frame,
            &mut app,
            "Place at XYZ",
            Some(&shot("invalid")),
        );
        assert_eq!(app.precise.xyz, ["1.125", "-0.125", "NaN"]);
        text(
            &frame(&mut app, vec![], None).0,
            "Enter a finite number for each coordinate.",
        );
        assert!(disk() == before);
        edit_coordinate(&mut frame, &mut app, "Z", "2.875");
        for (action, tag) in [
            ("Dock Right", "exact"),
            ("Maximize", "exact-side"),
            ("Restore", "exact-max"),
            ("Dock Bottom", "exact-right"),
            ("Float", "exact-bottom"),
            ("Cancel", "exact-return"),
        ] {
            press(width, &mut frame, &mut app, action, Some(&shot(tag)));
        }
        assert!(!app.precise_open());
        assert_eq!(app.state.world().world_data(), original);
        assert!(disk() == before && !app.state.can_undo());
        press(width, &mut frame, &mut app, "Window", None);
        press(width, &mut frame, &mut app, "Prefab Placement", None);
        assert_eq!(app.precise.xyz, ["1.125", "-0.125", "2.875"]);
        press(
            width,
            &mut frame,
            &mut app,
            "Place at XYZ",
            Some(&shot("exact-reopen")),
        );
        let placed = app.state.world().world_data();
        assert_eq!(
            placed.entities.len(),
            original.entities.len() + 3,
            "{:?}",
            app.status
        );
        let id = app.state.selected().unwrap();
        let coords = [1.125, -0.125, 2.875];
        assert_eq!(app.state.entity_position(id), Some(coords));
        assert!(
            app.state
                .world()
                .get::<PrefabInstance>(app.state.world().key(id).unwrap())
                .unwrap()
                .root
        );
        eprintln!("{width} root={id} xyz={coords:?}");
        assert_eq!(disk()[1], before[1]);
        press(
            width,
            &mut frame,
            &mut app,
            "Undo",
            Some(&shot("exact-placed")),
        );
        assert_eq!(app.state.world().world_data().entities, original.entities);
        assert!(!app.state.can_undo());
        press(width, &mut frame, &mut app, "Redo", None);
        assert_eq!(app.state.world().world_data().entities, placed.entities);
        press(width, &mut frame, &mut app, "Save", None);
        let saved = disk();
        assert_eq!(&saved[2..], &before[2..]);
        assert_eq!(
            EditorState::open(&root).unwrap().entity_position(id),
            Some(coords)
        );
    }
}

fn edit_coordinate(
    frame: &mut impl FnMut(
        &mut EditorApp<'_>,
        Vec<egui::Event>,
        Option<&std::path::Path>,
    ) -> (egui::FullOutput, egui::Rect),
    app: &mut EditorApp<'_>,
    label: &str,
    value: &str,
) {
    let (screen, _) = frame(app, vec![], None);
    // 罗盘也会画 XYZ，输入框须和预制体路径处在同一窗口。
    let top = text(&screen, "World position").y;
    let axis = screen
        .shapes
        .iter()
        .rev()
        .find_map(|shape| match &shape.shape {
            egui::Shape::Text(t)
                if t.galley.text() == label && (top..top + 90.).contains(&t.pos.y) =>
            {
                Some(t.pos + t.galley.rect.center().to_vec2())
            }
            _ => None,
        })
        .expect("缺少坐标输入标签");
    let pos = axis + egui::vec2(31., 0.);
    frame(app, vec![PointerMoved(pos)], None);
    for down in [true, false] {
        frame(app, vec![pointer(pos, down)], None);
    }
    let mut select = key(egui::Key::A);
    if let egui::Event::Key { modifiers, .. } = &mut select {
        modifiers.ctrl = true;
        modifiers.command = true;
    }
    frame(app, vec![select, egui::Event::Text(value.into())], None);
}
