//! 先核对变体定位和列表替换范围，再从依赖冲突恢复，并重开核对速度。
use super::*;
use xgc_world::{AnimationState, ComponentData, StateDef};

const VARIANT: &str = "Prefabs/Motion.prefab.json";
const WARNING: &str = "Variant blocked";
const ADDRESS: &str = r#"machine.states["Idle"].speed"#;

fn sample() -> (Scratch, HierarchyUi<'static>) {
    let (project, mut ui) = pillar();
    populate(&project.0, &mut ui.app.state);
    (project, ui)
}

fn populate(project: &Path, state: &mut EditorState) {
    let mut graph = AnimationState::default();
    graph.machine.initial = "Idle".into();
    graph.machine.states = ["Idle", "Walk", "Run"]
        .map(|s| StateDef {
            name: s.into(),
            clip: s.into(),
            ..Default::default()
        })
        .to_vec();
    let id = add_variant(
        project,
        state,
        VARIANT,
        ComponentData::from_component(&graph),
    );
    state
        .edit_field(
            id,
            AnimationState::ID.0,
            "machine.states[0].speed",
            Value::F64(3.25),
        )
        .unwrap();
}

fn conflict(state: &mut EditorState) {
    let id = EntityId::from_raw(22);
    state.select(Some(id));
    state
        .edit_field(
            id,
            AnimationState::ID.0,
            "machine.states[1].name",
            Value::String("Idle".into()),
        )
        .unwrap();
}

#[test]
fn variant_graph_preview_shows_binding_before_commit() {
    let (tmp, mut ui) = sample();
    let path = tmp.0.join(VARIANT);
    let before = fs::read(&path).unwrap();
    click(&mut ui, "Apply");
    let screen = ui.frame(vec![]);
    text(&screen, "Graph bindings");
    text(&screen, ADDRESS);
    click(&mut ui, "Cancel");
    assert_eq!(fs::read(path).unwrap(), before);
}

#[test]
fn variant_graph_preview_stops_conflict_before_confirm() {
    let (tmp, mut ui) = sample();
    ui.app.state.apply_selected_prefab().unwrap();
    conflict(&mut ui.app.state);
    let draft = ui.app.state.world().world_data();
    let files = || [VARIANT, ASSET, SCENE, MANIFEST].map(|p| fs::read(tmp.0.join(p)).unwrap());
    let before = files();
    click(&mut ui, "Apply");
    let screen = ui.frame(vec![]);
    text(&screen, WARNING);
    text(&screen, VARIANT);
    text(
        &screen,
        "Multiple graph items match. Resolve duplicates and preview again.",
    );
    click(&mut ui, "Apply Changes");
    text(&ui.frame(vec![]), WARNING);
    assert!(files() == before && ui.app.state.world().world_data() == draft);
    click(&mut ui, "Undo");
    text(
        &ui.frame(vec![]),
        "Scene, selection or draft changed. Preview again.",
    );
    // 撤销后在原对象上另起一条分支，修订号相同也不能沿用旧诊断。
    ui.app
        .state
        .edit_field(
            EntityId::from_raw(22),
            AnimationState::ID.0,
            "machine.states[1].name",
            Value::String("WalkFast".into()),
        )
        .unwrap();
    assert_eq!(ui.app.state.world().revision(), draft.revision);
    let screen = ui.frame(vec![]);
    text(&screen, "Scene, selection or draft changed. Preview again.");
    assert!(visible_text(&screen, WARNING).is_none());
    click(&mut ui, "Preview Selection");
    assert!(visible_text(&ui.frame(vec![]), WARNING).is_none());
    assert!(files() == before);
}

#[test]
#[ignore = "需 XGC_SAVE_PROJECT、XGC_WINDOWS_OUTPUT 及 GPU，使用独立工程副本"]
fn variant_graph_at_three_widths() {
    use super::super::{
        gpu::{frames_at, press},
        EditorApp,
    };
    use std::{path::PathBuf, time::Instant};
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let tmp = Scratch::new();
        let target = tmp.0.join("Graph Review");
        let mut state = EditorState::load(&root, false).unwrap();
        state.save_project_as(&target).unwrap();
        state.select(Some(EntityId::from_raw(22)));
        populate(&target, &mut state);
        let mut app = EditorApp::new(state, Default::default());
        let mut frame = frames_at(w, h, Instant::now);
        let shot = |tag: &str| out.join(format!("graph-{tag}-{w}.png"));
        let read = || {
            [ASSET, VARIANT, MANIFEST, "scenes/showcase.json"]
                .map(|p| fs::read(target.join(p)).unwrap())
        };
        let original = read();
        frame(&mut app, vec![], None);
        app.request_apply();
        frame(&mut app, vec![], None);
        let screen = frame(&mut app, vec![], None).0;
        text(&screen, ADDRESS);
        assert!(read() == original);
        press(
            w,
            &mut frame,
            &mut app,
            "Apply Changes",
            Some(&shot("binding")),
        );
        let saved = read();
        assert!(saved[1] != original[1] && saved[0] == original[0] && saved[2..] == original[2..]);
        let id = app.state.selected().unwrap();
        reorder(&mut app.state, id);
        app.request_apply();
        frame(&mut app, vec![], None);
        text(
            &frame(&mut app, vec![], Some(&shot("order"))).0,
            "Replace entire list",
        );
        press(w, &mut frame, &mut app, "Cancel", None);
        assert!(app.state.undo().unwrap() && read() == saved);
        conflict(&mut app.state);
        app.request_apply();
        frame(&mut app, vec![], None);
        let screen = frame(&mut app, vec![], None).0;
        text(&screen, WARNING);
        assert!(app.status.is_none());
        text(&screen, VARIANT);
        press(
            w,
            &mut frame,
            &mut app,
            "Apply Changes",
            Some(&shot("blocked")),
        );
        assert!(read() == saved);
        press(w, &mut frame, &mut app, "Undo", None);
        reorder(&mut app.state, EntityId::from_raw(22));
        text(
            &frame(&mut app, vec![], None).0,
            "Scene, selection or draft changed. Preview again.",
        );
        press(
            w,
            &mut frame,
            &mut app,
            "Preview Selection",
            Some(&shot("stale")),
        );
        let screen = frame(&mut app, vec![], None).0;
        assert!(visible_text(&screen, WARNING).is_none());
        text(&screen, "Run");
        press(
            w,
            &mut frame,
            &mut app,
            "Apply Changes",
            Some(&shot("retry")),
        );
        let written = read();
        assert!(written[0] != saved[0] && written[1..] == saved[1..]);
        let mut fresh = EditorState::open(&target).unwrap();
        let id = fresh
            .instantiate_prefab_file(Path::new(VARIANT), None)
            .unwrap();
        let world = fresh.world();
        let rows = &world
            .get::<AnimationState>(world.key(id).unwrap())
            .unwrap()
            .machine
            .states;
        assert_eq!(
            rows.iter()
                .map(|s| (s.name.as_str(), s.speed))
                .collect::<Vec<_>>(),
            [("Run", 1.), ("Walk", 1.), ("Idle", 3.25)]
        );
    }
}
fn reorder(state: &mut EditorState, id: EntityId) {
    let mut graph = state
        .world()
        .get::<AnimationState>(state.world().key(id).unwrap())
        .unwrap()
        .clone();
    graph.machine.states.reverse();
    state
        .edit_field(
            id,
            AnimationState::ID.0,
            "machine",
            graph.get_field("machine").unwrap(),
        )
        .unwrap();
}
