//! 在隔离的 Fox 工程里把第二个对象的表倒过来，按序号复制会改错状态或转场。
use super::{
    animation::fox_project, click, egui, text, visible_text, EditorState, EntityId, HierarchyUi,
    Scratch,
};
use xgc_world::{AnimationLayers, AnimationState, Component, TransitionCondition};

const FOX: EntityId = EntityId::from_raw(25);
const COPY: EntityId = EntityId::from_raw(26);

fn pair(adjust: impl FnOnce(&mut AnimationState, &mut AnimationLayers)) -> Scratch {
    let tmp = fox_project();
    let file = tmp.0.join("showcase.json");
    let mut data = xgc_store::load_world(&file).unwrap();
    data.entities.push(data.entities[0].clone().with_id(COPY));
    // 保留展示关卡真实相机，分开放置两个对象，避免蒙皮重叠。
    let origin = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../projects/XGame");
    for name in ["Scripts/CameraFollow.lua", "Scripts/CameraFollow.lua.meta"] {
        std::fs::copy(origin.join(name), tmp.0.join(name)).unwrap();
    }
    data.entities.extend(
        xgc_store::load_world(&origin.join("scenes/showcase.json"))
            .unwrap()
            .entities
            .into_iter()
            .filter(|e| e.id.raw() == 35),
    );
    xgc_store::save_world(&file, &data).unwrap();
    let mut state = EditorState::open(&tmp.0).unwrap();
    let w = state.world_mut().unwrap();
    let key = w.key(COPY).unwrap();
    w.get_mut::<xgc_world::Name>(key).unwrap().value = "Fox Copy".into();
    w.get_mut::<xgc_world::Transform>(key).unwrap().position[0] = 2.;
    w.get_mut::<xgc_world::GlobalTransform>(key)
        .unwrap()
        .position[0] = 2.;
    let mut layers = w.get::<AnimationLayers>(key).unwrap().clone();
    let s = w.get_mut::<AnimationState>(key).unwrap();
    s.machine.states.reverse();
    s.machine.transitions.reverse();
    s.parameters.insert("speed".into(), 1.);
    adjust(s, &mut layers);
    *w.get_mut(key).unwrap() = layers;
    xgc_store::save_world(&file, &w.world_data()).unwrap();
    tmp
}

fn graph(state: &EditorState, id: EntityId) -> &AnimationState {
    let w = state.world();
    w.get(w.key(id).unwrap()).unwrap()
}

fn selected(tmp: &Scratch) -> HierarchyUi<'static> {
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    ui.app.state.select_many(vec![FOX, COPY]);
    ui
}

fn search(ui: &mut HierarchyUi<'_>, query: &str) {
    click(ui, "Search common properties");
    ui.frame(vec![egui::Event::Text(query.into())]);
}

#[test]
fn graph_field_one_parameter_does_not_copy_map() {
    let tmp = pair(|s, _| {
        s.parameters.insert("私有".into(), 5.);
    });
    let mut ui = selected(&tmp);
    let initial = ui.app.state.world().world_data();
    search(&mut ui, "parameter speed");
    click(&mut ui, "Parameter");
    click(&mut ui, "Use #26");
    assert_eq!(graph(&ui.app.state, FOX).parameters.len(), 1);
    assert_eq!(graph(&ui.app.state, FOX).parameters["speed"], 1.);
    click(&mut ui, "Undo");
    assert!(ui.app.state.world().world_data() == initial && !ui.app.state.can_undo());
}

#[test]
fn graph_field_reordered_edges_use_names_and_condition() {
    let tmp = pair(|s, _| {
        s.machine.transitions.last_mut().unwrap().when = Some(TransitionCondition::AtLeast {
            parameter: "speed".into(),
            value: 0.,
        })
    });
    let mut ui = selected(&tmp);
    let mut expected = graph(&ui.app.state, FOX).clone();
    expected.machine.transitions[0].when = graph(&ui.app.state, COPY)
        .machine
        .transitions
        .last()
        .unwrap()
        .when
        .clone();
    search(&mut ui, "idle walk threshold at least");
    click(&mut ui, "Threshold");
    click(&mut ui, "Use #26");
    assert_eq!(graph(&ui.app.state, FOX), &expected);
}

#[test]
fn graph_field_pending_graph_blocks_the_group_clock() {
    let tmp = pair(|s, _| s.time = 2.);
    let mut ui = selected(&tmp);
    ui.app.state.select(Some(FOX));
    for label in ["Window", "Animator", "Edit Graph", "Add State", "Hide"] {
        click(&mut ui, label);
    }
    let before = ui.app.state.world().world_data();
    ui.app.state.select_many(vec![FOX, COPY]);
    search(&mut ui, "animation.state");
    click(&mut ui, "time (s)");
    let out = ui.frame(vec![]);
    if visible_text(&out, "Use #26").is_some() {
        click(&mut ui, "Use #26");
    }
    assert!(
        ui.app.state.world().world_data() == before && !ui.app.state.can_undo(),
        "批改时钟使未提交的状态图无法写回"
    );
    text(&out, "Graph draft on #25");
    click(&mut ui, "Resume Graph");
    click(&mut ui, "Return to Object");
    click(&mut ui, "Apply Graph");
    assert_eq!(graph(&ui.app.state, FOX).machine.states.len(), 4);
}

fn layers(state: &EditorState, id: EntityId) -> &AnimationLayers {
    let w = state.world();
    w.get(w.key(id).unwrap()).unwrap()
}

fn play(state: &mut EditorState) -> [(String, String); 2] {
    let original = state.world().world_data();
    state.play(Default::default()).unwrap();
    state.pause();
    state.step().unwrap().unwrap();
    let result = [FOX, COPY].map(|id| {
        let upper = layers(state, id)
            .layers
            .iter()
            .find(|l| l.name == "upper")
            .unwrap();
        (graph(state, id).state.clone(), upper.state.clone())
    });
    state.stop();
    assert!(state.world().world_data() == original);
    result
}

fn alternate(s: &mut AnimationState, l: &mut AnimationLayers) {
    use xgc_world::AnimLayer;
    if let Some(TransitionCondition::AtLeast { value, .. }) =
        &mut s.machine.transitions.last_mut().unwrap().when
    {
        *value = 0.;
    }
    let layer = &mut l.layers[0];
    layer.weight = 0.75;
    layer.parameters.insert("survey".into(), 4.);
    let m = layer.machine.as_mut().unwrap();
    if let Some(TransitionCondition::AtLeast { value, .. }) = &mut m.transitions[0].when {
        *value = 0.;
    }
    m.transitions.reverse();
    l.layers.insert(
        0,
        AnimLayer {
            name: "extra".into(),
            clip: "Walk".into(),
            ..Default::default()
        },
    );
}

#[test]
fn graph_field_base_and_layer_controls_survive_play_save_and_reopen() {
    for (q, expected) in [
        ("state idle walk threshold at least", ("Walk", "Natural")),
        (
            "upper natural survey threshold at least",
            ("Idle", "Survey"),
        ),
    ] {
        let tmp = pair(alternate);
        let mut ui = selected(&tmp);
        let old = play(&mut ui.app.state);
        assert_eq!(
            old,
            [
                ("Idle".into(), "Natural".into()),
                ("Walk".into(), "Survey".into())
            ]
        );
        let original = ui.app.state.world().world_data();
        let other = layers(&ui.app.state, COPY).clone();
        search(&mut ui, q);
        click(&mut ui, "Threshold");
        click(&mut ui, "Use #26");
        let after = play(&mut ui.app.state);
        assert_eq!(after[0], (expected.0.into(), expected.1.into()));
        assert_eq!(after[1], old[1]);
        assert_eq!(layers(&ui.app.state, COPY), &other);
        click(&mut ui, "Undo");
        assert!(ui.app.state.world().world_data() == original);
        assert_eq!(play(&mut ui.app.state), old);
        click(&mut ui, "Redo");
        click(&mut ui, "Save");
        let mut saved = EditorState::open(&tmp.0).unwrap();
        assert_eq!(play(&mut saved), after);
        assert_eq!(layers(&saved, COPY), &other);
    }
}

#[test]
fn graph_field_per_object_paths_reset_and_undo_keep_siblings() {
    use xgc_world::Value;
    for (query, button, paths, default) in [
        (
            "upper weight",
            "Weight",
            ["layers[0].weight", "layers[1].weight"],
            Value::F64(1.),
        ),
        (
            "upper parameter survey",
            "Parameter",
            [
                r#"layers[0].parameters["survey"]"#,
                r#"layers[1].parameters["survey"]"#,
            ],
            Value::F64(0.),
        ),
        (
            "upper fade time",
            "Fade time (s)",
            ["layers[0].fade_time", "layers[1].fade_time"],
            Value::F64(0.25),
        ),
        (
            "state idle loop",
            "Loop",
            ["machine.states[0].looping", "machine.states[2].looping"],
            Value::Bool(true),
        ),
        (
            "state idle speed",
            "Speed",
            ["machine.states[0].speed", "machine.states[2].speed"],
            Value::F64(1.),
        ),
        (
            "idle walk duration below",
            "Duration (s)",
            [
                "machine.transitions[1].duration",
                "machine.transitions[2].duration",
            ],
            Value::F64(0.),
        ),
    ] {
        let tmp = pair(|s, l| {
            alternate(s, l);
            l.layers[1].fade_time = 0.75;
            s.machine.states[2].looping = false;
            s.machine.states[2].speed = 4.;
            s.machine.transitions[2].duration = 1.5;
        });
        let mut ui = selected(&tmp);
        let start = ui.app.state.world().world_data();
        let component = if query.starts_with("upper") {
            AnimationLayers::ID
        } else {
            AnimationState::ID
        };
        let get = |state: &EditorState| {
            [FOX, COPY].map(|id| {
                state
                    .world()
                    .get_field(id, component, paths[usize::from(id == COPY)])
                    .unwrap()
            })
        };
        let original = get(&ui.app.state);
        assert_ne!(original[0], original[1], "{query}");
        search(&mut ui, query);
        click(&mut ui, button);
        click(&mut ui, "Use #26");
        assert_eq!(
            get(&ui.app.state),
            [original[1].clone(), original[1].clone()],
            "{query}"
        );
        click(&mut ui, "Reset Field");
        assert_eq!(get(&ui.app.state), [default.clone(), default]);
        click(&mut ui, "Reset Field");
        click(&mut ui, "Undo");
        click(&mut ui, "Undo");
        assert!(ui.app.state.world().world_data() == start && !ui.app.state.can_undo());
    }
}

#[test]
fn graph_field_ambiguous_and_missing_entries_have_no_bulk_actions() {
    for (q, button, reason) in [
        ("private", "Parameter", "Missing on #25"),
        ("upper weight", "Weight", "Ambiguous target on #26"),
        (
            "idle walk threshold at least",
            "Threshold",
            "Ambiguous target on #26",
        ),
        ("state run loop", "Loop", "Ambiguous target on #26"),
    ] {
        let tmp = pair(|s, l| {
            s.parameters.insert("private".into(), 2.);
            l.layers.push(l.layers[0].clone());
            s.machine
                .transitions
                .push(s.machine.transitions.last().unwrap().clone());
            s.machine.states.push(s.machine.states[0].clone());
        });
        let mut ui = selected(&tmp);
        search(&mut ui, q);
        click(&mut ui, button);
        let out = ui.frame(vec![]);
        text(&out, reason);
        for disabled in ["Reset Field", "Use #25", "Use #26"] {
            assert!(visible_text(&out, disabled).is_none());
        }
        assert!(!ui.app.state.can_undo());
    }
}

#[test]
fn graph_field_escaped_parameter_keys_keep_exact_case() {
    let tmp = pair(|_, _| {});
    let mut ui = selected(&tmp);
    let w = ui.app.state.world_mut().unwrap();
    let key = "力量.A[\"b\"]";
    for (i, id) in [FOX, COPY].into_iter().enumerate() {
        let entity = w.key(id).unwrap();
        let params = &mut w.get_mut::<AnimationState>(entity).unwrap().parameters;
        params.insert(key.into(), i as f32);
        params.insert("力量.a[\"b\"]".into(), 4.);
    }
    search(&mut ui, "力量");
    // 大小写相近的两个键都保留。展开第一个后不应出现跨键复制。
    click(&mut ui, "Parameter");
    click(&mut ui, "Use #26");
    assert_eq!(graph(&ui.app.state, FOX).parameters[key], 1.);
    assert_eq!(graph(&ui.app.state, FOX).parameters["力量.a[\"b\"]"], 4.);
}

#[test]
fn graph_field_layer_draft_blocks_only_the_layer_stack() {
    let tmp = pair(alternate);
    let mut ui = selected(&tmp);
    ui.app.state.select(Some(FOX));
    for label in [
        "Window",
        "Animator",
        "upper",
        "Edit Graph",
        "Add State",
        "Hide",
    ] {
        click(&mut ui, label);
    }
    ui.app.field_query = "animation.layers".into();
    text(&ui.frame(vec![]), "Graph draft on #25");
    ui.app.state.select_many(vec![FOX, COPY]);
    search(&mut ui, "upper weight");
    click(&mut ui, "Weight");
    let out = ui.frame(vec![]);
    text(&out, "Graph draft on #25");
    assert!(visible_text(&out, "Use #26").is_none() && visible_text(&out, "Reset Field").is_none());
    // 同一实体的基础层仍独立可写，提交附加层草稿不能覆盖它。
    ui.app.state.select_many(vec![COPY, FOX]);
    search(&mut ui, "parameter speed");
    click(&mut ui, "Parameter");
    click(&mut ui, "Use #26");
    assert_eq!(graph(&ui.app.state, FOX).parameters["speed"], 1.);
    for label in ["Graph draft", "Return to Object", "Apply Graph"] {
        click(&mut ui, label);
    }
    assert_eq!(
        layers(&ui.app.state, FOX).layers[0]
            .machine
            .as_ref()
            .unwrap()
            .states
            .len(),
        3
    );
    assert_eq!(graph(&ui.app.state, FOX).parameters["speed"], 1.);
}

#[test]
fn graph_field_out_of_range_layer_cannot_overwrite_group_and_reset_recovers() {
    let tmp = pair(|_, l| l.layers[0].weight = 3.);
    let mut ui = selected(&tmp);
    let original = ui.app.state.world().world_data();
    search(&mut ui, "upper weight");
    click(&mut ui, "Weight");
    click(&mut ui, "Use #26");
    assert!(ui.app.status.as_deref().unwrap().contains("Weight"));
    assert!(ui.app.state.world().world_data() == original && !ui.app.state.can_undo());
    click(&mut ui, "Reset Field");
    for id in [FOX, COPY] {
        assert_eq!(layers(&ui.app.state, id).layers[0].weight, 1.);
    }
    click(&mut ui, "Undo");
    assert!(ui.app.state.world().world_data() == original && !ui.app.state.can_undo());
}

#[test]
#[ignore = "需要 GPU 和 XGC_WINDOWS_OUTPUT，写入范围仅限隔离的 Fox 副本"]
fn graph_field_reordered_at_three_widths() {
    use super::super::gpu::{frames_at, press};
    use std::{path::PathBuf, time::Instant};
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let tmp = pair(alternate);
        let mut state = EditorState::open(&tmp.0).unwrap();
        let initial = state.world().world_data();
        let before = play(&mut state);
        state.select_many(vec![FOX, COPY]);
        let mut app = super::EditorApp::new(state, Default::default());
        let mut frame = frames_at(w, h, Instant::now);
        let shot = |tag: &str| out.join(format!("graph-field-{tag}-{w}.png"));
        press(w, &mut frame, &mut app, "Search common properties", None);
        frame(
            &mut app,
            vec![egui::Event::Text("idle walk threshold at least".into())],
            None,
        );
        press(w, &mut frame, &mut app, "Threshold", None);
        press(w, &mut frame, &mut app, "Use #26", Some(&shot("mixed")));
        let screen = frame(&mut app, vec![], Some(&shot("applied"))).0;
        assert!(visible_text(&screen, "Use #26").is_none());
        let after = play(&mut app.state);
        eprintln!("{w}   {before:?} -> {after:?}");
        assert_eq!(after[0], ("Walk".into(), "Natural".into()));
        assert_eq!(after[1], before[1]);
        press(w, &mut frame, &mut app, "Undo", None);
        assert!(app.state.world().world_data() == initial && !app.state.can_undo());
        app.state.select(Some(FOX));
        for label in ["Window", "Animator", "Edit Graph", "Add State", "Hide"] {
            press(w, &mut frame, &mut app, label, None);
        }
        app.state.select_many(vec![FOX, COPY]);
        let screen = frame(&mut app, vec![], None).0;
        text(&screen, "Graph draft on #25");
        assert!(visible_text(&screen, "Reset Field").is_none());
        press(
            w,
            &mut frame,
            &mut app,
            "Resume Graph",
            Some(&shot("guard")),
        );
        press(
            w,
            &mut frame,
            &mut app,
            "Return to Object",
            Some(&shot("draft")),
        );
        press(w, &mut frame, &mut app, "Cancel Graph", None);
        press(w, &mut frame, &mut app, "Hide", None);
        assert!(app.state.world().world_data() == initial && !app.state.can_undo());
        let world = app.state.world_mut().unwrap();
        let second = world.key(COPY).unwrap();
        let edges = &mut world
            .get_mut::<AnimationState>(second)
            .unwrap()
            .machine
            .transitions;
        edges.push(edges.last().unwrap().clone());
        app.state.select_many(vec![FOX, COPY]);
        let screen = frame(&mut app, vec![], Some(&shot("blocked"))).0;
        text(&screen, "Ambiguous target on #26");
        assert!(visible_text(&screen, "Reset Field").is_none());
        press(w, &mut frame, &mut app, "Inspect #26", None);
        assert_eq!(app.state.selected(), Some(COPY));
        press(w, &mut frame, &mut app, "Edit Graph", Some(&shot("review")));
        let fourth = graph(&app.state, COPY).machine.transitions[3].clone();
        press(w, &mut frame, &mut app, "#5", None);
        press(w, &mut frame, &mut app, "Below", Some(&shot("fifth")));
        press(w, &mut frame, &mut app, "Apply Graph", None);
        let changed = &graph(&app.state, COPY).machine.transitions;
        assert_eq!(changed[3], fourth);
        assert!(matches!(
            changed[4].when,
            Some(TransitionCondition::Below { .. })
        ));
        press(w, &mut frame, &mut app, "Undo", None);
        press(w, &mut frame, &mut app, "Undo", None);
        assert!(app.state.world().world_data() == initial && !app.state.can_undo());
    }
}

#[test]
fn graph_field_component_keyword_and_keyboard_adjustment() {
    use super::super::key;
    let tmp = pair(alternate);
    let mut ui = selected(&tmp);
    let original = ui.app.state.world().world_data();
    search(&mut ui, "parameters speed");
    click(&mut ui, "Parameter");
    click(&mut ui, "0.00");
    ui.frame(vec![key(egui::Key::ArrowUp)]);
    ui.frame(vec![key(egui::Key::Enter)]);
    for id in [FOX, COPY] {
        assert_eq!(graph(&ui.app.state, id).parameters["speed"], 0.01);
    }
    click(&mut ui, "Undo");
    assert!(ui.app.state.world().world_data() == original && !ui.app.state.can_undo());
}

#[test]
fn graph_field_inspect_missing_layer_parameter_goes_to_the_matching_layer() {
    let tmp = pair(|_, l| {
        l.layers[0].parameters.insert("special".into(), 2.);
    });
    let mut ui = selected(&tmp);
    let original = ui.app.state.world().world_data();
    search(&mut ui, "special");
    click(&mut ui, "Parameter");
    click(&mut ui, "Inspect #25");
    assert_eq!(ui.app.state.selected(), Some(FOX));
    click(&mut ui, "Edit Graph");
    text(&ui.frame(vec![]), "#25   upper");
    click(&mut ui, "Cancel Graph");
    assert!(ui.app.state.world().world_data() == original && !ui.app.state.can_undo());
}

mod picking;
mod prefab;

#[test]
fn graph_field_oversized_parameter_cannot_clamp_the_group() {
    use super::super::key;
    let tmp = pair(alternate);
    let mut ui = selected(&tmp);
    let original = ui.app.state.world().world_data();
    search(&mut ui, "parameters speed");
    click(&mut ui, "Parameter");
    click(&mut ui, "0.00");
    ui.frame(vec![egui::Event::Text("1e45".into())]);
    ui.frame(vec![key(egui::Key::Enter)]);
    assert!(
        ui.app.state.world().world_data() == original && !ui.app.state.can_undo(),
        "speed = {:?}",
        graph(&ui.app.state, FOX).parameters["speed"]
    );
    assert!(
        ui.app
            .status
            .as_deref()
            .is_some_and(|s| s.contains("Parameter")),
        "{:?}",
        ui.app.status
    );

    click(&mut ui, "0.00");
    ui.frame(vec![egui::Event::Text("0.25".into())]);
    ui.frame(vec![key(egui::Key::Enter)]);
    for id in [FOX, COPY] {
        assert_eq!(graph(&ui.app.state, id).parameters["speed"], 0.25);
    }
    click(&mut ui, "Undo");
    assert!(ui.app.state.world().world_data() == original && !ui.app.state.can_undo());
}
