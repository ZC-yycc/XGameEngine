//! 预览变体的真实事件定位键，并在基底产生歧义时直接指出依赖文件。
use super::*;
use xgc_world::{AnimEvent, Animator, ComponentData};

const VARIANT: &str = "Prefabs/Leap.prefab.json";
const WARNING: &str = "Variant blocked";
const ADDRESS: &str = r#"events["name:Land"].time"#;

fn sample() -> (Scratch, HierarchyUi<'static>) {
    let (project, mut ui) = pillar();
    populate(&project.0, &mut ui.app.state);
    (project, ui)
}

fn populate(project: &Path, state: &mut EditorState) {
    let file = project.join(ASSET);
    let mut data = xgc_store::load_prefab(&file).unwrap().into_flat().unwrap();
    data.entities[0]
        .components
        .push(ComponentData::from_component(&Animator {
            events: vec![AnimEvent::new("Land", 0.125), AnimEvent::new("Jump", 0.25)],
            ..Default::default()
        }));
    xgc_store::save_prefab(&file, &xgc_store::PrefabDefinition::Flat { world: data }).unwrap();
    let path = project.join(VARIANT);
    xgc_store::save_prefab(
        &path,
        &xgc_store::PrefabDefinition::Variant {
            base: "guid://3444c856a89c3140a1b95ceed99f4989".into(),
            overrides: vec![],
            structure: vec![],
        },
    )
    .unwrap();
    fs::write(
        path.with_extension("json.meta"),
        r#"(guid: "00000000000000000000000000000063", kind: Prefab)"#,
    )
    .unwrap();
    state.revert_selected_prefab().unwrap();
    let id = state
        .instantiate_prefab_file(Path::new(VARIANT), None)
        .unwrap();
    state.save().unwrap();
    state
        .edit_field(id, Animator::ID.0, "events[0].time", Value::F64(0.75))
        .unwrap();
}

fn conflict(state: &mut EditorState) {
    let id = EntityId::from_raw(22);
    state.select(Some(id));
    state
        .edit_field(
            id,
            Animator::ID.0,
            "events[1].name",
            Value::String("Land".into()),
        )
        .unwrap();
}

#[test]
fn variant_event_preview_shows_binding_before_commit() {
    let (tmp, mut ui) = sample();
    let path = tmp.0.join(VARIANT);
    let before = fs::read(&path).unwrap();
    click(&mut ui, "Apply");
    let screen = ui.frame(vec![]);
    text(&screen, "Event bindings");
    text(&screen, ADDRESS);
    click(&mut ui, "Cancel");
    assert_eq!(fs::read(path).unwrap(), before);
}

#[test]
fn variant_event_preview_stops_conflict_before_confirm() {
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
            Animator::ID.0,
            "events[1].name",
            Value::String("Takeoff".into()),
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
fn variant_event_at_three_widths() {
    use super::super::{
        gpu::{frames_at, press},
        EditorApp,
    };
    use std::{path::PathBuf, time::Instant};
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let tmp = Scratch::new();
        let target = tmp.0.join("Event Review");
        let mut state = EditorState::load(&root, false).unwrap();
        state.save_project_as(&target).unwrap();
        state.select(Some(EntityId::from_raw(22)));
        populate(&target, &mut state);
        let mut app = EditorApp::new(state, Default::default());
        let mut frame = frames_at(w, h, Instant::now);
        let shot = |tag: &str| out.join(format!("variant-{tag}-{w}.png"));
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
        let mut events = app
            .state
            .world()
            .get::<Animator>(app.state.world().key(id).unwrap())
            .unwrap()
            .clone();
        events.events.swap(0, 1);
        app.state
            .edit_field(
                id,
                Animator::ID.0,
                "events",
                events.get_field("events").unwrap(),
            )
            .unwrap();
        app.request_apply();
        frame(&mut app, vec![], None);
        text(
            &frame(&mut app, vec![], Some(&shot("order"))).0,
            "Replace entire event list",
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
        app.state
            .edit_field(
                EntityId::from_raw(22),
                Animator::ID.0,
                "events[1].name",
                Value::String("Takeoff".into()),
            )
            .unwrap();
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
        text(&screen, "Takeoff");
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
        assert_eq!(
            world
                .get::<Animator>(world.key(id).unwrap())
                .unwrap()
                .events,
            [
                AnimEvent::new("Land", 0.75),
                AnimEvent::new("Takeoff", 0.25)
            ]
        );
    }
}
